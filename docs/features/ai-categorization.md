# Feature: Optional AI transaction categorization

> Last updated: 2026-12-17

## Context

The deterministic categorization pipeline (rules + offline brand knowledge base) only categorizes
merchants it already knows; the long tail of unknown merchants stays in the inbox for manual
sorting. This feature adds an **opt-in** LLM categorizer that absorbs that long tail, with a
swappable provider (Anthropic, OpenAI, Google Gemini, Mistral, OpenRouter, Ollama, or a custom
OpenAI-compatible endpoint) and member-tunable autonomy. Nothing is sent to a provider until an
administrator configures one and a member runs the job, and it never overrides a rule or manual
choice.

The AI provider (provider type, API key, model, base URL) is configured at runtime through
**Admin → Settings → AI categorization** and stored encrypted in the database — no env vars,
no restart required. In the desktop app, where advanced mode is off by default and hides
administration screens, an admin whose AI categorization is not yet set up sees an **Enable
advanced mode** entry in the Budget "To categorize" **Automate** menu; selecting it enables
advanced mode and opens `/admin?tab=ai` directly.

## How it works

AI is a **fallback layer**, not a replacement. The deterministic pipeline runs first and always
wins; the LLM is only asked about transactions still uncategorized afterwards, and only when the
member asks for it. There is no per-member switch: the job runs only from an explicit request
(the **Automate** menu or the MCP tool), so that request is the opt-in, and the action is offered
whenever a provider is configured (`aiAvailable` on `GET /api/budget/settings`). The switch that
used to sit in Budget → Manage had to be found and turned on after configuring the provider, and
the menu offered nothing until then; see the
[decision](../decisions/2026-12-01-ai-categorization-without-member-switch.md). It runs as a **background job** (not inline during sync, which must stay fast
and offline), triggered on demand from the inbox.

When a member clicks "Categorize with AI", `POST /api/transactions/categorize-ai` returns **202
immediately** and launches a server-side job (`AiCategorizationJobService`). The client polls
`GET /api/transactions/categorize-ai/status` for progress (an MCP client does the same with
`start_ai_categorization` and `get_ai_categorization_status`, scope `budget:ai-write`; see
[Budget + OAuth2 tools in MCP](./mcp-budget-oauth2.md)) — the budget Categorize tab shows "AI
categorizing… X/total" and **resumes on page reload** (tab-close-survive). Only one job runs per
member at a time (atomic guard).

The job processes a snapshot of uncategorized transaction IDs on visible accounts (a hidden
account counts nowhere in the budget, see [Account visibility](./account-visibility.md)) in
**chunks of size C**
(`ai.max-concurrency`, clamped 1..16 — set in Settings → Intelligence artificielle → the service
dialog → « Avancé » → « Demandes en même temps », a whole-number field that keeps itself within
1..16). It controls how many categorization requests run concurrently: higher values speed up
categorization, while lower values help avoid provider rate-limit errors or overloading a local
model. The settings form defaults it to **8** for Anthropic, OpenAI, and OpenRouter, and **4** for
the other providers, a first service included (and resets it to **4** when the provider is
removed). Each chunk runs C
`categorizer.categorize()` calls **concurrently** on a dedicated inference executor, then commits
the chunk's results in its own transaction. Progress increments after every chunk. Results are
written only while the row is still uncategorized and not manually categorized, so a merge or
member edit committed during a slow model call wins over the delayed answer. If a merge retires
the target row before the result returns, its audit row is stored with no `transaction_id` and
status `TARGET_RETIRED`, without failing the chunk's other audit writes.

### Providers and defaults

The admin page shows the saved service as a summary (name, model, and the address only when it
differs from the service's default) with « Tester la connexion », « Modifier » and a bin that
removes it after a confirmation; with none saved, a line says the rules alone sort operations and
« Choisir un service » opens the same dialog. The dialog asks for the service, the model and the
key; the address and the number of requests at once sit behind « Avancé », except for the custom
service, whose address is required and stays in view. A success of the connection test shows
« Le service répond. » alone, since the server words its outcome in English; a failure keeps the
server's words, which carry the provider's reason. Saving closes the dialog with a notification.

The dialog pre-fills the base URL, model, and parallel-request defaults when a provider is
selected. A change of provider always starts from the defaults of the new provider, or from the
saved values when the user comes back to the saved provider:

| Key | Label | Default base URL | Default model | API key | Default parallel requests |
|---|---|---|---|---|---|
| `anthropic` | Anthropic | `https://api.anthropic.com` | `claude-haiku-4-5` | required | 8 |
| `openai` | OpenAI | `https://api.openai.com` | `gpt-4o-mini` | required | 8 |
| `gemini` | Google Gemini | `https://generativelanguage.googleapis.com/v1beta/openai` | `gemini-flash-latest` | required | 4 |
| `mistral` | Mistral | `https://api.mistral.ai` | `mistral-small-latest` | required | 4 |
| `openrouter` | OpenRouter | `https://openrouter.ai/api` | `anthropic/claude-3.5-haiku` | required | 8 |
| `ollama` | Ollama | `http://ollama:11434` (`http://localhost:11434` in the desktop app) | `qwen3:0.6b` | not used | 4 |
| `custom` | Other (OpenAI-compatible) | required (empty by default) | empty | optional | 4 |

A base URL may end with the API suffix (`/v1`, or `/api` for Ollama): the backend does not add
it twice, so `http://localhost:1234/v1` works for a local OpenAI-compatible server.

The stored API key is bound to its provider and host. The connection test and the model list use
the key of the request when it is not blank. With a blank key they use the stored key only when
the provider is the saved one and the base URL has the same origin (scheme, host, port) as the
saved one. A save that changes the provider without a new key clears the stored key.

### Model suggestions endpoint

`POST /api/admin/settings/ai/models` accepts `{ provider, baseUrl, apiKey }` (the same shape as the
connection test) and always responds HTTP 200 for a valid request:

- `{"ok": true, "models": ["id-a", "id-b"]}` on success
- `{"ok": false, "message": "...", "models": []}` on failure

The admin form queries it when opening an already-configured provider whose requirements are met,
after leaving the API key or base URL field when requirements are met, or right after choosing
Ollama. Suggestions attach to the free-text model field via a native `<datalist>`; the saved model
always stays in the field even if absent from the list, and a failure shows a muted hint without
blocking manual entry.

For each uncategorized transaction the model is given the member's **own category slugs** (its
taxonomy), a few **few-shot examples** from the member's recent manual choices, and the cleaned
`merchantLabel` + amount. It returns a slug + confidence as **structured JSON**. The member's
`AiCategorizationMode` and confidence threshold then decide what happens:

- `AUTO_ALL` — always set the category.
- `AUTO_HIGH_CONFIDENCE` (default) — set it when `confidence ≥ threshold`, else store a suggestion.
- `SUGGEST` — only store a suggestion.

A stored suggestion lives on the transaction (`ai_suggested_category_id` + `ai_confidence`). The
inbox does not show it today: the 2026-11-20 redesign dropped the "AI: Transport · 92%" chip and the
preselection, and the To categorize rows open on an empty category field.

### Key files

- `TransactionCategorizerPort.java` — the provider-agnostic port; `categorize()` returns `CategorizationResult` (slug + confidence + prompt + token usage)
- `backend-rs/src/ai/` — Spring AI `ChatClient` implementation; parses the first non-thinking generation with text using a `BeanOutputConverter` and reads `ChatResponse` usage
- `NoopCategorizer.java` — default when no provider is configured
- `backend-rs/src/ai/mod.rs` — `TransactionCategorizerPort` bean; delegates to cached categorizer from `AiConfigProvider`
- `AiCategorizationConfig.java` — wires the `TransactionCategorizerPort` as a `DynamicTransactionCategorizer` (resolves the provider at call time via `AiConfigProvider`)
- `backend-rs/src/ai/mod.rs` — builds a `ChatModel` at runtime from DB config (OpenAI/OpenRouter/Anthropic/Ollama)
- `AiConfigProvider.java` — resolves + caches the active categorizer; rebuilt on save (no restart)
- `AiExecutorConfig.java` — dedicated `ThreadPoolTaskExecutor` (`inferenceExecutor`) for concurrent AI calls
- `AiProviderConfig.java` — plain Java `record` for provider config
- `backend-rs/src/admin/settings.rs` — enum: `OPENAI`, `OPENROUTER`, `ANTHROPIC`, `OLLAMA`
- `AiCallLog.java` — JPA entity: per-call audit record (prompt, response, tokens, latency, status, provider/model, chosen category, applied flag)
- `AiCallLogRepository.java` — JPA repository for `AiCallLog`
- `backend-rs/src/admin/ai.rs` — `saveAll(List)` persists a batch of call rows, `prune()` enforces the 2000-row retention cap
- `backend-rs/src/budget/ai_job.rs` — background job: snapshot → chunked concurrent categorize → per-chunk commit → progress tracking; one-per-member guard (`ConcurrentHashMap.compute`)
- `CategorizationService.java` — `loadAiContext`, `uncategorizedIds`, `inputsFor`, `applyAiResults` are the real entry points consumed by the job service (`aiCategorizeUncategorized` was removed)
- `backend-rs/src/budget/ai_job.rs` — poll response: `{ running, total, processed, applied, suggested, done, error }`
- `backend-rs/src/budget/categorization.rs` — `POST /api/transactions/categorize-ai` (202) + `GET /api/transactions/categorize-ai/status`
- `backend-rs/src/mcp/tools/ai.rs` — the same job over MCP; the status is aggregate counters, without the error text
- `backend-rs/src/admin/settings.rs` — `PUT /api/admin/settings/ai` + `POST /api/admin/settings/ai/test` + `POST /api/admin/settings/ai/models` + `GET /api/admin/ai-calls`
- `backend-rs/migrations/V41__ai_categorization.sql` — settings + suggestion columns
- `backend-rs/migrations/V42__ai_call_log.sql` — `ai_call_log` table
- `frontend/.../pages/budget/ManageTab.tsx` — the AI row of the budget preferences: mode and
  sensitivity when a provider is configured, a link to configure one (admin) otherwise
- `frontend/.../pages/budget/CategorizeTab.tsx` — "Categorize with AI" in the Automate menu + live job progress
- `frontend/.../pages/admin/sections/AiCategorizationSection.tsx` — admin UI, Astryx: the summary
  card and the `ProviderForm` dialog (service `Selector`, model with `<datalist>` suggestions,
  API key, « Avancé » with the address and a `NumberInput` for parallel requests, the test)
- `frontend/.../pages/admin/sections/AiActivitySection.tsx` — « Journal des demandes », advanced
  mode: a side panel (a sheet on a phone) listing the calls fifty at a time, each with its outcome
  in words and, opened, its model, category, tokens, time taken and exchanged texts

### Flow

```
sync / import ─► deterministic pipeline (rules → brand KB) ─► still uncategorized?
                                                                     │
member clicks "Categorize with AI" ──► POST /api/transactions/categorize-ai
                                              │
                                     202 Accepted + AiJobStatus{RUNNING}
                                              │
                                    job starts (one per member, atomic guard)
                                              │
                           snapshot of uncategorized tx IDs
                                              │
                               ┌── chunk (size = ai.max-concurrency) ──┐
                               │  C concurrent categorize() calls        │
                               │  SpringAiCategorizer → LLM             │
                               │  CategorizationResult: slug+conf+       │
                               │    prompt+tokens → AiCallLogService     │
                               │                                         │
                               │  confidence ≥ threshold (or AUTO_ALL)  │
                               │    yes → set categoryRef                │
                               │    no  → store suggestion (not shown)   │
                               │                                         │
                               │  per-chunk DB commit → progress++       │
                               └────────── repeat until done ───────────┘
                                              │
                     client polls GET /api/transactions/categorize-ai/status
                     → { status, processed, total } (survives tab close/reload)
```

### Token & prompt audit log

Every AI call — whether it sets a category, stores a suggestion, or fails — is recorded in the
`ai_call_log` table (Flyway **V42**). Each row stores: prompt sent, raw model response, input/output
token counts, latency ms, status, provider + model name, the chosen category slug, and whether it
was applied. The table is pruned to the **newest 2000 rows** after each write.

Admins read the log in advanced mode, under Settings → Intelligence artificielle → « Journal des
demandes »: « Ouvrir le journal » opens a side panel (a sheet on a phone) that sums up the calls
and the tokens, then lists the calls fifty at a time, newest first. Each row names the operation,
its time and tokens, and its outcome in words: « Rangée » (`OK`, applied), « Suggérée » (`OK`, kept
as a suggestion), « Transaction supprimée » (`TARGET_RETIRED`, the transaction was merged away
while the call was in flight), « Aucune catégorie » (`EMPTY`) or « Échec » (`ERROR`, the only one in red).
Opening a row shows the model, the chosen category slug with its confidence, the tokens sent and
received, the time taken, the error if any, and the request and answer texts; the details mount
only while open. The data is served by `GET /api/admin/ai-calls` (admin-only), read only while the
panel is open.

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Spring AI `ChatClient` | Already a dependency (MCP); one interface for all 3 providers | Hand-rolled WebClient adapters; LangChain4j |
| Fallback over uncategorized only | Preserves the precise deterministic pipeline; minimizes inference | LLM as the whole engine |
| Choices keyed by category `slug` | Stable round-trip + human-readable labels for a small model | Keying by category id |
| `spring.ai.model.chat=none` default | Suppresses Spring AI auto-configuration; the `ChatModel` is built at runtime by `AiChatModelFactory` from DB config, so the app boots cleanly with no model and no env vars | Always-on / a separate feature flag |
| Suggestion stored on the transaction | Inbox renders without re-running inference each load | Recompute on every inbox load |

## Gotchas / Pitfalls

- **Provider calls never follow a redirect.** The HTTP client of the AI providers has redirects
  off, so a `3xx` to another host cannot carry `x-api-key` or `Authorization` there; it fails the
  call instead.

- **Never inline in sync.** `autoCategorize` runs per-transaction during import and must stay
  offline/fast — the LLM only runs in the separate background job.
- **The `categoryRef != null` guard is sacred.** The job only ever iterates the already-
  uncategorized set; a model answer for a slug the member doesn't have is ignored.
- **Job state is in-memory.** `AiCategorizationJobService` holds the `AiJobStatus` in a
  `ConcurrentHashMap` keyed by member ID. A JVM restart loses in-flight jobs; the client will see
  the status endpoint return `NOT_STARTED` and the user must re-trigger. Acceptable for a
  single-instance self-hosted setup.
- **One job per member.** The atomic guard (`ConcurrentHashMap.compute`) prevents double-submission;
  re-clicking "Categorize with AI" while a job is running returns the existing `AiJobStatus` (no stacking).
- **Provider config is runtime admin, not env.** Provider, API key, model, and base URL are stored
  in `app_setting` (DB-only, key encrypted via `CryptoEncryption`). There are no `AI_*` env vars.
  Saving the config triggers an immediate cache rebuild in `AiConfigProvider` — no restart needed.
  OpenRouter reuses the OpenAI-compatible client with a different base URL.
- **Audit log holds financial data.** `ai_call_log` contains the full prompt (which includes
  merchant label + amount). The endpoint is admin-only; retention is capped at 2000 rows to bound
  exposure.
- **Anthropic requires `max_tokens`.** `AnthropicChatModel.builder()` carries `maxTokens=500` in
  its default options, but `AiChatModelFactory` passes its own `defaultOptions` (for the model id),
  which *replaces* them — so the factory sets `ANTHROPIC_MAX_TOKENS` (4096) itself. Property-based
  defaults do not reach this manually built model because auto-configuration is disabled.
  Without it every Anthropic call fails with `400 max_tokens: Field required`. The cap covers
  thinking + answer; tokens are billed as generated, so the headroom costs nothing.
- **No sampling parameters for Anthropic.** The builder defaults also carried `temperature=0.8`;
  current Claude models reject non-default sampling values with a 400, so the factory sets none.
- **Thinking models put a thinking generation first.** Claude Haiku 5.5 (and the other Claude 5.x
  models) think by default, and Spring AI maps the thinking block to the *first* `Generation`
  (empty text under the default `display: omitted`, a summary under `display: summarized`).
  `ChatClient...responseEntity()` and `.content()` read only that one, so the categorizer and the
  admin Test button use `SpringAiCategorizer.answerText()`, which skips generations Spring AI tags
  as thinking (`signature` / `data` property) and takes the first one with text. A response with
  no text at all (e.g. thinking used up `max_tokens`) is an `ERROR` for the categorizer and a
  failed Test (`ok=false`), never a silent success. Disabling
  thinking is not an option: Opus 5.5 / Sonnet 5.5 reject `thinking: disabled` with a 400.
- **Console API keys only.** Spring AI authenticates with `x-api-key`: a Console key (personal,
  service-account or workspace) works; a Claude Pro/Max subscription token (`sk-ant-oat…`) does
  not, and the API is billed to the Console organization, not the subscription. A key that isn't
  scoped to a workspace needs an `anthropic-workspace-id` header Picsou doesn't send yet (400).
- **Spring AI is on 1.1.x** since the MCP keep-alive fix — see
  [ADR](../decisions/2026-10-27-spring-ai-1-1-for-mcp-sse-keep-alive.md); the two Anthropic
  pitfalls above were observed on 1.1.8.
- **Only slugged categories are offered** to the model in v1 (the default taxonomy); user-created
  categories without a slug are not AI-targetable yet.

## Tests

- `CategorizationServiceTest` — `aiCategorize_*` cases: each mode, the threshold boundary, unknown
  slug ignored, model abstain ignored, disabled = no-op (and never calls the model).
- `AiCategorizationJobServiceTest` — job lifecycle: starts, processes chunks, increments progress,
  finishes; one-per-member guard (second call returns existing status); error path sets `done=true, error=<message>`.
- `AiCallLogServiceTest` — `saveAll(List)` persists rows; `prune()` deletes oldest rows when count
  exceeds 2000.
- `BudgetSeedWriteOnReadPostgresTest` — boots the full context with the three provider starters
  present and runs `V41`+`V42` on real Postgres (verifies `none` keeps startup clean).
- `SpringAiCategorizerTest` — a thinking-block-first response (empty or summarized) is parsed from
  the text block; the exact `BeanOutputConverter` format instructions are sent and audited; a
  fenced answer parses and token usage is recorded; no text at all is an `ERROR`; `unknown`
  yields no suggestion.
- `AiConfigProviderTest` — `test_thinking*` / `test_summarizedThinkingOnly_isNotOk`: thinking then
  `OK` passes; thinking only (empty or summarized) fails.
- `AiChatModelFactoryTest` — the Anthropic model pins `maxTokens=4096` for thinking + answer,
  preserves the model ID, and leaves temperature unset.
- `AiActivitySection.test.tsx` — the log is read only once open, the summary, each outcome in
  words, one request open at a time, a failure's error, the empty and error states, the pages.
- `AiCategorizationSection.test.tsx` — provider order and defaults, the saved values restored,
  the summary (default address unsaid), the test outcome, model suggestions (on open, after the
  key, for Ollama, failure), the required fields, the kept key bound to its origin, parallel
  requests clamped to 1..16 and preserved on edit, removal after confirmation.
- `CategorizeTab.test.tsx` — no preselection and no chip on a row with a suggestion; "Categorize
  with AI" is offered once a provider is configured; the progress shows, busy, while the job runs.

## Running Ollama in Docker

The Docker Compose file ships an optional `ollama` service behind a compose profile:

```bash
docker compose --profile ollama up -d ollama
docker compose exec ollama ollama pull qwen3:0.6b
```

Then in **Admin → Settings → AI categorization**, select "Ollama". The base URL is pre-filled as
`http://ollama:11434` (the `ollama` container is on the same Docker network as the backend; the
desktop app pre-fills `http://localhost:11434`).

## Links

- ADR: [2026-06-26-ai-transaction-categorization.md](../decisions/2026-06-26-ai-transaction-categorization.md)
- ADR: [2026-06-26-ai-provider-runtime-admin-config.md](../decisions/2026-06-26-ai-provider-runtime-admin-config.md) — supersedes env-based provider selection
- Related: [budget-rules.md](./budget-rules.md) Phase 3 (`RuleSuggestionPort`, a sibling idea)
