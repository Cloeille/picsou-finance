# Feature: Budget categorization rules — authoring UX

> Last updated: 2026-12-24
> Status: **Phase 1 implemented.** Phases 2 & 3 are roadmap (vision only, not detailed design).

## Context

Picsou already has a categorization rules engine, but the only way to "teach" it from a transaction is a binary **"Remember a rule"** switch that blindly learns a rule on the *entire* counterparty. Users cannot choose *which part* of a transaction label should drive the rule (e.g. only the word `MB`, or `MB` + `Factures`). This feature turns rule authoring into a **direct, no-code, click-the-words** interaction, and lays out a roadmap toward a full rule scripter and optional AI-assisted suggestions.

## Scope

- **Phase 1 (implemented):** "Remember a rule" becomes a **button**. The user clicks individual **words** of a transaction's label to build a rule by pure selection (one or several words, not necessarily adjacent). Beautiful, no scripting. The rule applies to the current transaction **and retro-applies to matching history** (with a checkable preview list). An AND/OR toggle (`KEYWORDS_ALL` / `KEYWORDS_ANY`) controls the match semantics. A cherry-pick per-row checkbox on the preview list lets the user scope retro-apply to a selected subset.
- **Phase 2 (roadmap):** a separate **"Rules"** section with a full condition/action rule builder *à la* Actual Budget, UI/UX inspired by **Apple Shortcuts**.
- **Phase 3 (roadmap):** optional **AI-assisted rule suggestion** behind a port, with a local (Ollama) adapter and a bring-your-own-key adapter. **Off by default.**

## How it works (Phase 1)

### Existing engine (recap — unchanged foundations)

- `CategorizationRule` (`backend-rs/src/ledger/model.rs`, table from `V33__budget_foundation.sql`): `member_id`, `match_type`, `pattern`, `category_id`, `priority`, `source` (USER/AUTO), `created_at`.
- `RuleMatchType`: `COUNTERPARTY` (exact, case-insensitive on `counterparty`) and `KEYWORD` (case-insensitive substring on `counterparty` **or** `description`).
- Precedence (`CategorizationService`): (1) `categoryRef != null` guard — never overrides an existing category; (2) USER/AUTO rules, `priority DESC, id ASC`, first match wins; (3) brand KB fallback; (4) uncategorized.
- Today's learn flow: `PUT /transactions/{id}/category { categoryId, createRule }` → `learnRule()` creates an **AUTO COUNTERPARTY** rule on the whole counterparty, idempotently.
- `PUT /transactions/{id}/category { categoryId: null }` puts the operation back among the ones to categorize (`category_id` and `category_manual` cleared, so the rules and the AI job may file it again): the client's undo of a first categorization. Leaving `categoryId` out is still a 422, and `createRule: true` with a `null` category is refused too.
- Rules **do not** retro-apply: `recategorizeUncategorized()` only touches *uncategorized* rows.

### Backend additions

1. **Two new match types** (`RuleMatchType`):
   - **`KEYWORDS_ALL`** (AND): `pattern` holds space-joined tokens; the matcher splits on space and requires **every** token to be a case-insensitive substring of the match source. Single-word selections collapse to one token (equivalent to a `KEYWORD`).
   - **`KEYWORDS_ANY`** (OR): at least one of the space-split tokens must match. Same tokenization and match-source broadening as `KEYWORDS_ALL`.
   - **No migration needed.** `categorization_rule.match_type` is a plain `VARCHAR(20)` with no `CHECK` constraint (V33 `budget_foundation.sql`, line 30), so adding enum values is a Java-only change — the same deliberate "string, not a native PG enum, so the value set can grow without a migration" choice already made for `merchant_alias.match_type` (V39).
2. **Match source includes `merchantLabel` (3 sources).** `CategorizationService.matches()` receives `(counterparty, description, merchantLabel)` as three strings; `KEYWORD`, `KEYWORDS_ALL`, and `KEYWORDS_ANY` all test all three. This guarantees *the words the user sees and clicks are the words the rule matches* — dissolving the display-vs-match mismatch.
3. **Dry-run preview.** `POST /api/categorization-rules/preview { matchType, pattern }` → `{ matchCount, transactions: [...] }`: a **checkable list** of the transactions the rule would change — rows where `category_ref IS NULL OR category_manual = false`, on visible accounts only (a hidden account counts nowhere in the budget, #838). Lives on the existing `CategorizationRuleController` (`/api/categorization-rules`). Each row carries its amount with its `nativeCurrency`. Feeds both the live "concerns N transactions" counter and the per-row cherry-pick checkboxes in the picker UI.
4. **Retro-apply on creation.** Rule creation categorizes all matching transactions **respecting the manual-override guard** — it never overwrites a category the user set by hand. Honoring this needs a way to tell *manually set* categories apart from *auto-rule* ones, which the schema does not record today (the engine only knows `categoryRef != null`). Add a `transaction.category_manual` boolean (Flyway **V45** — `V45__category_manual.sql`; V42–V44 were already taken by other migrations; default `false`); it is set `true` **only** on the manual inbox path (`categorize()` with the user picking a category) and by Revolut-pocket detection (so a learned rule can never clobber a `virement-interne` transfer leg — see `revolut-pockets.md`). Retro-apply and the preview count both target rows where `category_ref IS NULL OR category_manual = false`. The preview count reflects exactly what will change. This is a deliberate departure from the uncategorized-only `recategorizeUncategorized`. (A dedicated `POST /api/categorization-rules/{id}/apply` for re-running an existing rule is deferred to Phase 2, where rules become independently editable.)
5. **Generalized learning.** The categorize/create-rule request carries `{ categoryId, createRule, rulePattern?, ruleMatchType?, applyToTransactionIds?: number[] }`. When `applyToTransactionIds` is present, retro-apply is **scoped to that subset** (the rows the user checked in the preview list); otherwise it applies to all matching uncategorized/auto rows. Idempotency check reuses `findFirstByMemberIdAndMatchTypeAndPatternIgnoreCase` with the new type.

### Frontend additions

- In `CategorizeTab.tsx` `InboxRow`, replace the plain truncated `<p>` label with a tokenized, click-to-select word picker, and turn the "Remember a rule" `Switch` into a **"Create rule"** button.
- `<RuleDialog>` (`components/budget/RuleDialog.tsx`), Astryx throughout:
  - Tokenizes the displayed label (`merchantLabel || counterparty || description`) on whitespace + punctuation, preserving original casing. Each word is an Astryx `ToggleButton` (a plus when left out, a check when kept); every word is kept at first. Tokens that hold a UUID (e.g. `To EUR MB:<uuid>` in Revolut pocket labels) are shown shortened as plain text and never offered: no other operation carries them.
  - **Match mode** is an Astryx `SegmentedControl` under "The label must hold": "All these words" (`KEYWORDS_ALL`) or "Any of these words" (`KEYWORDS_ANY`).
  - Assembles the kept words into the pattern and shows a **live preview** (queried via TanStack Query keyed by `['budget', 'rule-preview', matchType, debouncedPattern]` with `AbortSignal` cancellation, debounced on token edits): "N other operations match", then an Astryx `CheckboxList`, one row per operation with its date and the category it currently has, all ticked, in a frame that scrolls so the actions stay in view. "Untick the ones that should not go to Courses." The count says *match*, not *will change*: a row may already sit in the chosen category. Confirmation pressed with no word kept says so under the words; it stays disabled while the preview is debouncing or fetching, so stale transaction IDs from an earlier preview can never be submitted.
- **Surface:** one Astryx `Dialog` (`purpose="form"`, 560 px, padding 6) at every width, like the app's other dialogs: below 640 px its two actions stack at full width with "Create the rule" on top.
- **When it is offered:** after the operation is filed, never before. Choosing a category in the To categorize tab files the row at once (`useCategorizeMany`, `createRule: false`) and its notice holds "Create a rule" beside "Undo" for ten seconds; the dialog then opens for the category just chosen ("Operations whose label holds the chosen words will go to Courses"), so it no longer asks for a category. Confirming sends `PUT /transactions/{id}/category` with `createRule: true` on the row already filed, which learns the rule and retro-applies it. When the dialog closes, the focus goes to the first operation still to classify.
- API/hooks: extend `budgetApi`/`features/budget/hooks.ts` with `previewRule()` and `updateRule()`/`useUpdateRule()`, and reuse `createRule()`/`categorize()`.
- **Managing existing rules:** existing rules are listed, created, edited, and deleted in **Budget → Manage** (`/budget/settings#rules`, `RulesCard` in `ManageTab.tsx`). Clicking a rule's edit button opens `RuleForm` pre-filled with its match type, pattern, and target category and saves via `PUT /api/categorization-rules/{id}`. From the **To categorize** tab (`CategorizeTab.tsx`), the **Automate** menu includes a **Manage rules** shortcut (available to every member) that navigates to `/budget/settings#rules` and scrolls `RulesCard` into view.

```
InboxRow → category chosen → filed → notice [Create a rule] [Undo]
        ▼
RuleDialog (Astryx Dialog)
  tokenize label → toggle words → KEYWORDS_ALL/ANY pattern (segmented control)
        │  debounced
        ├─► POST /categorization-rules/preview  → "N other operations match"
        ▼  confirm
  categorize(tx) + createRule(KEYWORDS_ALL/ANY) + retro-apply (manual-guarded, optional applyToTransactionIds subset)
```

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| `KEYWORDS_ALL` / `KEYWORDS_ANY` (AND/OR toggle) | Covers "all words must appear" and "any one word" in a single UX gesture; small, contained engine change | Contiguous-only single `KEYWORD` (can't express scattered words) |
| Add `merchantLabel` to match fields | Words shown == words matched; removes silent non-firing rules | Map clicks back to raw field (fragile, surprising) |
| Retro-apply with manual-guard + preview count | Instant, "magic" payoff without clobbering manual choices | Apply blindly (mass mis-tag risk) / never retro-apply (feels inert) |
| One dialog at every width | Room for preview + count; on a phone it keeps 16 px around it and stacks its actions, as every other dialog of the app | Inline-in-row (cramped, no room for preview); a bottom sheet on phones only for this dialog |
| Reuse `ColorPicker` toggle pattern for tokens | Existing, polished, accessible interaction precedent | Bespoke selection styling |

## Gotchas / Pitfalls

- **Retro-apply must respect the manual-override guard.** Never overwrite a manually set category; the preview count must count only rows that will actually change, or the "N transactions" promise lies.
- **Idempotent learning for the new type.** Dedupe learned rules on `(matchType, pattern)`, not just `COUNTERPARTY`.
- **Tokenization vs matching parity.** Tokenize and match against the *same* normalized text (case-insensitive); punctuation stripped for display tokens must not change the stored pattern's match behavior.
- **Priority.** Learned `KEYWORDS_ALL` rules default to `priority 0` like today's learned rules; multi-word rules are naturally more specific but priority ordering still decides ties — surfacing/reordering priority is a Phase 2 concern.
- **Preview/confirm synchronization.** `usePreviewRule` is a `useQuery` keyed by `(matchType, pattern)` rather than a `useMutation` driven from an effect, and `applyToIds` is derived directly from the active preview response minus user-unchecked rows. Editing tokens or switching `KEYWORDS_ALL`/`KEYWORDS_ANY` cancels superseded requests, clears stale rows/unchecked state, and keeps "Create rule" disabled until the matching preview settles.
- **UUID-heavy labels.** For pocket rows like `To EUR MB:<uuid>`, the picker should let the user select `MB` without forcing selection of the noisy UUID token — selection is per-word, so this works, but the tokenizer should treat the UUID as its own (skippable) token.

## Roadmap (not specified in detail here)

### Phase 2 — full rule scripter (Actual Budget × Apple Shortcuts)

Conditions/actions model (store as Postgres `JSONB` columns on a rules table; the current single-`pattern` row can't hold arrays):

```jsonc
{
  "conditionsOp": "and",            // and | or
  "conditions": [
    { "field": "counterparty", "op": "contains", "value": "MB" },
    { "field": "description",  "op": "matches",  "value": "facture.*" },  // regex (new)
    { "field": "amount",       "op": "lt",       "value": -50.0 }          // amount (new)
  ],
  "actions": [ { "field": "category", "op": "set", "value": 7 } ]
}
```

- Fields: `counterparty`, `description`, `merchantLabel`, `amount`, `date`, `account`, `category`, `merchantBrandId`. Operators: `is/isNot`, `contains/notContains`, `matches` (regex — new), `oneOf/notOneOf`, `gt/lt/gte/lte`.
- Shortcuts UX to borrow: condition/action **cards** with verb-first summaries, **inline pill tokens** for values, live "matches N" feedback, **drag-to-reorder** for priority (finally exposing the hidden `priority` field), 44px+ touch targets.
- Refs: [Actual Budget rules](https://actualbudget.org/docs/budgeting/rules/), [custom rules](https://actualbudget.org/docs/budgeting/rules/custom/).

### Phase 3 — optional AI rule suggestion (off by default)

- **Apple Foundation Models is NOT reachable** from Picsou (Swift-only, on-device, no REST/browser access). Dropped unless a separate native companion app is ever shipped.
- A new `RuleSuggestionPort` (mirroring `PriceProviderPort`) with two adapters: **Ollama sidecar** (local small model, Docker-native, `logprobs` → confidence) and **BYOK proxy** (user key, AES-GCM encrypted, backend-injected). Confidence feeds the existing silent auto-confirm machinery (cf. recurring detection, commit `fa443b0`).
- **Shipped sibling (2026-06-26):** the *direct categorizer* half of this idea now exists as `TransactionCategorizerPort` — instead of proposing a rule pattern, it categorizes the uncategorized transaction itself (Ollama / OpenAI-compatible / Claude via Spring AI, off by default). See [`ai-categorization.md`](./ai-categorization.md) and its ADR. A future `RuleSuggestionPort` can reuse the same provider plumbing.

## Tests

- `CategorizationServiceTest` (extension) — `KEYWORDS_ALL` (all tokens required) and `KEYWORDS_ANY` (any token sufficient) matching, case-insensitive, order-independent; `merchantLabel` now matched by `KEYWORD`/`KEYWORDS_ALL`/`KEYWORDS_ANY`; precedence and manual guard unchanged.
- `a_null_category_puts_the_operation_back_among_the_ones_to_categorize` (`backend-rs/tests/integration/budget.rs`) — `null` clears the category and the manual flag, the row is back in `/transactions/uncategorized`, a rule without a category and a missing field are refused, another member gets a 404.
- `RulePreviewServiceTest` / endpoint test — preview returns `{ matchCount, transactions }` for rows where `category_ref IS NULL OR category_manual = false`; `applyToTransactionIds` scopes retro-apply to the given subset.
- Retro-apply test — applies to matching uncategorized/auto rows, never overwrites manual categories; idempotent on re-run.
- `learnRule` idempotency for `KEYWORDS_ALL`.
- Frontend: `RuleDialog.test.tsx` (tokenize, toggles, pattern assembly, the UUID token shown but not offered, the preview list ticked by default, out-of-order previews, Cancel, the save in progress); `CategorizeTab.test.tsx` (the rule offered by the notice, the focus handed to the first operation left once the dialog closes); `e2e/operations.spec.ts` (a rule learned from the notice with one row left out).

## Links

- Related: `docs/features/budget.md`, `docs/decisions/2026-06-02-budget-cycle-and-categorization.md`, `docs/decisions/2026-06-09-merchant-kb-and-budget-ia.md`.
- Sibling feature (shares categorization): `docs/features/revolut-pockets.md`.
- Phase 3 ADR to write if pursued: "Optional AI rule suggestion via RuleSuggestionPort".
