# Feature: Frontend Error Display (`formatApiError` / `safeBackendMessage`)

> Last updated: 2026-12-22

## Context

Sync flows used to surface raw payloads to the user — e.g. *"Enable Banking auth
failed: {"code":400,"message":"Redirect URI not allowed",...}"* — because every
caller did its own ad-hoc message extraction (`err.message`, `err.response.data`,
or a hand-written regex). Helpers in `frontend/src/lib/errors.ts` now normalise Axios errors
into a friendly, **leak-free, translated** string.

Two later additions hardened this:

- **Leak guard** (`safeBackendMessage`): some backend strings carry internals
  (a `TransientObjectException`, a `.java:NN` frame, the axios
  `"Request failed with status code N"` boilerplate). Those must never reach the
  user — they're filtered and replaced by a friendly fallback.
- **Status-aware translation** (`formatApiError`): the default for component call
  sites. Maps the HTTP status to an i18n key, falling back to a backend message
  only when it's user-safe.

## How it works

### `safeBackendMessage(err): string | null`

Walks the Axios error in priority order and returns the first **user-safe** string,
or `null`:

1. `err.response.data.detail` — Spring's RFC 7807 `ProblemDetail` field.
   - If the string contains `{`, slice from the first brace and try `JSON.parse`;
     on success use the embedded `message`. This handles adapter strings of the
     form `"Enable Banking auth failed: {...}"` where the upstream JSON body has
     been concatenated into the human message.
   - Otherwise consider `detail` verbatim.
2. `err.response.data.message` — for endpoints that bypass `ProblemDetail`.
3. `err.message` — last resort; if it starts with `{` try the same JSON parse.

Every candidate must pass `isSafeMessage` — non-empty **and** not matching
`LEAK_PATTERN` (`Exception`, `.java`, `java.`/`org.`/`com.picsou`, the axios
`"Request failed with status code N"` boilerplate, "stack trace"). Anything that
fails is skipped; if nothing safe remains the function returns `null`.

### `extractErrorMessage(err, fallback)`

Now a thin wrapper: `safeBackendMessage(err) ?? fallback` (fallback defaults to the
French *"Une erreur est survenue"*). Use it only outside React, where no translator
is in scope.

### `formatApiError(err, t, fallbackKey = 'common.error')`

The preferred helper for components. Status-first, then safe-message, then key:

Axios transport errors without an HTTP status use `common.errors.network` when their code
is `ERR_NETWORK`, `ECONNABORTED`, or `ETIMEDOUT`. The translated message says that Picsou's
server is unreachable and asks the user to check the connection and retry. An HTTP response
keeps the status handling below, even if the error also carries a transport code.

1. **401 → `common.errors.unauthorized`, 429 → `common.errors.tooManyRequests`,
   ≥500 → `common.errors.serverError`** — always translated (the backend body here
   is absent or the vague "An unexpected error occurred").
2. Otherwise `safeBackendMessage(err)` — a user-safe backend reason passes through
   verbatim (this is why 4xx guard messages like *"Cannot delete the last
   administrator"* survive and aren't flattened to a generic string).
3. Else `403 → common.errors.forbidden`, anything else → `t(fallbackKey)`.

### `skipGlobalErrorRedirect` on Axios requests

The shared Axios client still redirects ordinary GET 5xx failures to the global
`/error/500` page. A query may opt out with `skipGlobalErrorRedirect: true` only
when it is scoped to a self-contained UI surface that can display the error
inline. The first use is bank institution search inside `AddAccountModal`: an
Enable Banking connector failure is actionable in the modal and should not tear
down the Accounts page.

### Pages that keep their place on a 5xx

On the home page, Accounts, one account and Analysis, a 5xx on a read of priced figures
(`READ_WITH_RETRY` in `lib/api-client.ts`: dashboard, accounts, holdings, prices, history, pyramid,
diversification) does not redirect: its block shows `ErrorState` with a retry when it has
nothing to show, or keeps the figures it had under a `RefreshFailed` line. Live `/prices` are the
exception: without them the lines silently keep the prices they came with, and their date. An open account page also
stays under that line when a refresh answers 404: a form may be open on it. The positions card is
not shown on a tab whose last read had no line, even when its refresh failed: the first positions
of a new account then wait for the next read, two minutes later at most. A reverse proxy that cuts a slow answer (504) therefore costs one block,
not the page. Every other read there still redirects, because its block would hide the failure (a
loan without its schedule shows the whole loan as owed), and so does the account list the
add-account dialog asks for (`includeHidden`). A favourite's performance only says it failed: it is
read again with the period or the page. Add a read to the list only once its
block handles `isError`.

### A load that lasts

`components/shared/SlowLoadingNotice.tsx` goes beside the placeholders of those pages. It says
nothing for 3 s, then that the page is still loading; after 10 s, that this is longer than usual.
It adds that Picsou still responds only while `/actuator/health` does, asked again every 15 s.
A failed check only takes that back: it may be queued behind the page's own requests. The notice
is a `role="status"` region, mounted empty and outside `aria-busy` so that a screen reader
announces each change.

### Error pages and the crash screen

`/error/403`, `/error/500` and any unknown address show `pages/error/ErrorScreen.tsx`: an
icon, a title in words (« Page introuvable », « Accès réservé », « Picsou n'a pas pu
répondre »), one sentence on what to do, then « Retour » when the tab came from another page of
the app and « Revenir à l'accueil ». The status is never the title. The 500 page keeps it for a
bug report as « Code de l'erreur : 502. », and only a three-digit `?code=`: the address is
anyone's to write, so other text in it is never shown. A signed-in member sees the page inside
the app; a visitor sees it in a card under the wordmark (`ErrorLayout` with `PublicPage`). A
render crash anywhere shows `ErrorBoundary`'s card with « Recharger la page ». Inside a page the router
catches the crash first, so the routes carry `RouteError.tsx` as their `errorElement`: a page of the app
shows the message inside the shell, whose menu still works (the telemetry runtime, which reports the
crash, lives there too), and the pages outside it show the same card.

A lazy file that does not load (often an old tab after an update of the server) first reloads the page by
itself (`lib/chunk-reload.ts`). If it fails again, the message says that a part of Picsou did not load and
suggests clearing the site's cache or turning off extensions (#1402). The automatic reload happens at most
once every 10 minutes per tab (its time is kept in `sessionStorage`), longer than a browser waits for a file.
Another file that loads never re-arms it: a page whose own file loads while a nested one keeps failing would
otherwise reload forever. The button always reloads, whatever `sessionStorage` holds.

### Direct bank connector failures

`features/sync/sidecar-errors.ts` translates typed codes from requests and
polled jobs. Only sync requests and failed import jobs use the import message
for `INTERNAL_ERROR`. Sign-in, status checks and disconnects use the general
server error and keep the technical code available.
The panel gives local validation errors priority and keeps their report
button hidden. A legacy problem detail is accepted only when the entire string
is an allowlisted code. An unknown code falls back to a translated message.
`ConnectorDiagnostic.tsx` uses the same code filter for the optional disclosure
in Sync all and in connector error cards. Opening the code sends no request.

### Key files

- `frontend/src/lib/errors.ts` — `safeBackendMessage`, `extractErrorMessage`,
  `formatApiError`, plus private `tryParseJson` / `isSafeMessage` / `LEAK_PATTERN`.
  No external deps.
- `frontend/src/lib/api-client.ts` — global 403 / setup-required / 5xx / 401
  interceptors, plus `skipGlobalErrorRedirect` for inline-handled GET failures.
- `frontend/src/lib/errors.test.ts` — 18 Vitest cases: the 8 original
  `extractErrorMessage` branches, 5 leak-guard cases on `safeBackendMessage`
  (rejects exception classes, `.java`/package strings, axios boilerplate, stack
  traces; accepts a genuine message), and 5 `formatApiError` cases (status mapping,
  4xx safe-message passthrough, 403 fallback, fallback key, no-leak-on-400).

Used by:

- Enable Banking setup credentials, key generation/import, and connection-test requests.
  These forms use the shared formatter instead of rendering raw Axios strings or response
  details. A structured failure returned by the configuration test retains its provider hint.

- `frontend/src/pages/sync/BankSyncTab.tsx` — replaces hand-written extraction in
  `completeMutation.onError` and `initiateMutation.onError`.
- `frontend/src/pages/sync/TradeRepublicTab.tsx` — `formatAuthError` fallback.
- `frontend/src/components/sync/BoursoPanel.tsx` uses the shared sidecar formatter.
- `frontend/src/pages/sync/FinaryTab.tsx` — replaces `err instanceof Error ? err.message : ...`.
- `frontend/src/pages/sync/CryptoExchangeTab.tsx`,
  `frontend/src/pages/sync/CryptoWalletTab.tsx` — error states show
  `extractErrorMessage(error)`.
- `frontend/src/pages/admin/sections/{Security,EnableBanking}Section.tsx` — TanStack
  Query mutation `error` rendered through the helper.
- `frontend/src/pages/admin/sections/MembersSection.tsx` — member-delete failure shown
  **inside** `ConfirmDialog` via `formatApiError(deleteMember.error, t)`.
- `frontend/src/pages/settings/FamilySettingsPage.tsx` — a refused sharing save in a
  notification, `formatApiError` as its description, the server's value refetched.
- `frontend/src/pages/settings/security/{ExportDataDialog,RecoveryCodesDialog,MfaEnrollDialog}.tsx`
  — replaced raw `err.message` / `` `${status} — …` `` displays with
  `formatApiError(err, t)` (keeping their existing 401/429-specific branches).

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| `detail.indexOf('{')` + `slice` + `JSON.parse` | Spring `ProblemDetail.detail` is a flat `String`; adapters concatenate upstream JSON bodies into it. Slicing from the first brace + parsing handles arbitrary nesting. | Regex (`/\{.*\}/`) — fragile on nested braces from nested upstream errors and on multi-line payloads. |
| Skip `"Request failed with status code N"` | Axios's default `err.message` for non-2xx — completely useless to a non-technical user. | Returning it as a fallback (regression on the very UX bug this fixes). |
| Caller-supplied `fallback` | Each page wants a domain-specific default (`sync.tr.errors.unknownError`, `sync.bourso.errors.serverError`, `common.retry`). | One global fallback string — pages would still wrap it in their own `||`. |
| Default fallback in French | The app's primary locale is FR; English users hit the explicit `t(...)` override path anyway. | English default — would surface to FR users on the rare path where the caller forgot to pass a fallback. |
| Pure function in `lib/`, no React import | Reusable from non-component code (e.g. mutation `onError` callbacks, test files) and trivially mockable. | A custom hook (`useErrorMessage`) — overkill for a string transform. |

## Gotchas / Pitfalls

- **The fallback is for "no message at all", not "message but ugly".** If
  `err.response.data.detail` is `"Server error"` the helper returns `"Server error"`
  even when you passed a nicer fallback. Pages that want to map status codes to
  friendly strings (TradeRepublicTab's `formatAuthError`) must do the mapping
  *before* calling `extractErrorMessage` — only the unmapped tail should fall
  through to the helper.
- **`err.message` vs `err.response.data.message`.** Axios sets both, with
  different semantics: `err.message` is *Axios's* description ("Request failed with
  status code 400"), `err.response.data.message` is the server's body field. The
  helper consults the body first to avoid showing the Axios string when a real
  message is one level deeper.
- **`detail.indexOf('{')` matches the first `{` anywhere.** A detail string like
  *"Operation failed for {customerId}"* will trigger a (failed) parse, which
  silently falls through to returning the raw `detail`. That's the correct
  behaviour but worth understanding before tweaking the regex/slice logic.
- **Type cast `err as { response?: ...; message?: ... }`.** The helper accepts
  `unknown` for safety but does no runtime guards beyond the `typeof string`
  checks. If a non-Axios shape (e.g. a thrown plain string) reaches it, none of
  the branches match and the fallback is returned — which is the intended
  behaviour.

## Tests

- `frontend/src/lib/errors.test.ts` — 18 cases, all green via `make test-frontend`.
  - `extractErrorMessage` (8): Spring detail with embedded JSON; plain Spring
    detail; `data.message` when no detail; JSON inside `err.message`; plain
    `err.message`; the Axios `"Request failed with status code N"` skip; fallback
    when only the Axios boilerplate is present; fallback when nothing matches.
  - `safeBackendMessage` (5): rejects exception-class strings, `.java`/package
    references, axios boilerplate, and stack traces; accepts a real user-facing
    message; `null` when nothing safe is present.
  - `formatApiError` (5): 401/429/5xx → generic translated keys ignoring the body;
    user-safe 4xx reason passthrough; 403 → forbidden key when no safe message;
    provided `fallbackKey` honoured; no internals leaked even on a 400.
- `frontend/src/pages/error/{ErrorScreen,ServerErrorPage}.test.tsx`,
  `frontend/src/app/{routes,error-shell}.test.tsx` — the titles, Back only with in-app history,
  the home link, the status kept only when it is three digits, the shell for a member only.
- No integration test wires this through a real Axios call — by design; the
  helpers are pure functions and the contract is asserted at the unit level.

## Links

- Backend error contract this consumes:
  [`docs/conventions/error-handling.md`](../conventions/error-handling.md) —
  `ProblemDetail` shape and the `detail` field semantics.
- First consumer outside `pages/sync/`:
  [`admin-page.md`](./admin-page.md) (mutation error rows).
