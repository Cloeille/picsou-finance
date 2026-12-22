# Convention: Error Handling

## The error type

Every handler returns `AppResult<T>`. `AppError` (`backend-rs/src/error.rs`) is the one error
enum, rendered as an RFC 7807 problem body; the variants and their statuses are defined there.

## Rules

- **Handlers return errors with `?`** and never build a response for a failure by hand.
- **A module with its own failures keeps its own error type** and converts it into `AppError` at
  the edge. `EbError` (`backend-rs/src/sync/enable_banking/error.rs`) is the model: an upstream
  failure becomes a 422 with a message safe to show and an optional `code`, logged at WARN.
- **External errors** (bank APIs, crypto exchanges, price providers) never reach the client raw:
  the response carries a message written for the user, the log carries the upstream detail.
- **`Internal` never exposes its message.** The client gets the generic 500, the log gets
  `Unhandled exception: …` at ERROR.
- **404 messages are ID-free** (`"Account not found"`, checked by `not_found_messages_name_no_id`).

### Validation error shape (422)

```json
{
  "type": "about:blank",
  "title": "Validation failed",
  "status": 422,
  "detail": null,
  "errors": {
    "name": "must not be blank",
    "targetAmount": "must be greater than 0.01"
  }
}
```

A request body implements `Validate` (`backend-rs/src/http/json.rs`); the `Json<T>` extractor
runs it before the handler. When two errors hit the same field, the first wins.

### Codes

Use `AppError::coded` for a domain error the frontend must translate or react to
(`PORTFOLIO_INCOMPLETE`, `MFA_ACTIVE`). Codes are API contracts; messages remain English
diagnostics and must not be parsed.

## Don'ts

- **Never answer a failure with a hand-built body** — return an `AppError`.
- **Never put an upstream message, a path or a type name in a detail** the user sees.
- **Never turn a missing upstream value into a plausible number.** A wallet RPC response that
  is an error or lacks its `result` fails the sync with a 422, it does not report a balance
  of 0. See [`docs/features/crypto-tracking.md`](../features/crypto-tracking.md).

## Swallowing rules (backend)

An error that is neither returned nor logged is a bug unless the failure is *expected and
irrelevant* (a POSIX `chmod` on Windows, a non-numeric cell while sniffing a CSV header).
Everything else follows two rules:

- **Keep the cause.** The user-facing message is deliberately generic, so the log line is the
  only remaining record of what actually broke: log the original error where it is replaced.
- **Log at the level the failure deserves.** Expected upstream flakiness → `tracing::warn!`
  with the message. A failure that should not happen is a bug → `tracing::error!` with the
  error. Auto-sync entry points split the two: an upstream failure is WARN, anything else is
  ERROR.

## Logging outside-controlled values (backend)

The log output keeps each event on one line: a line break or a control character inside an
event becomes `?` (`OneLine` in `backend-rs/src/logging.rs`), so a logged value cannot forge a
log line. On top of that, wrap a value an outsider controls in a one-line helper at the call
site (`log_safe` in `backend-rs/src/identity/common.rs`, `safe` in
`backend-rs/src/sync/enable_banking/wire.rs`): request parameters and headers, usernames
(user-chosen and renamable), user-supplied tickers, uploaded file names and content, upstream
response bodies and status texts. The helper replaces line breaks and control characters, so a logged value
cannot forge a log line. Log an identifier that
must stay private as a fingerprint (`fingerprint` in the same file), never in full. Don't wrap
ids, enums, numbers or the app's own constants.

## Swallowing rules (frontend)

Degrade only when the degraded state is *honest*: a failed live-price call keeps
the backend prices (values stay right, only freshness is lost), a failed
clipboard write leaves text the user can select. Never degrade in a way that
turns missing data into a plausible number — a failed holdings fetch must reject
its query so the surface renders `ErrorState`, not a portfolio total that quietly
omits an account.

## Frontend display

Two helpers in `frontend/src/lib/errors.ts` turn an Axios error into a string. Both read the
backend's own message through `safeBackendMessage`, which keeps it only when it is user-safe
(`LEAK_PATTERN` in that file lists what is not: class names, stack traces, Axios boilerplate
such as `"Request failed with status code N"`) and otherwise returns `null`.

- **`formatApiError(err, t, fallbackKey?)`** is the default wherever `t` is in scope. It is
  translated and status-aware: a network failure, 401, 429 and 5xx always get a `common.errors.*`
  key. Another 4xx keeps the backend's specific reason when it is user-safe (for example
  "Cannot delete the last administrator"), then `403` gets `common.errors.forbidden`, anything
  else `fallbackKey` (default `common.error`).
- **`extractErrorMessage(err, fallback)`** is `safeBackendMessage(err) ?? fallback`, with no
  status mapping. Use it where no translator is in scope, or where the caller passes its own
  translated fallback (as the sync panels do).

Never render `err.message` or `err.response?.data?.detail` yourself: the first is usually the
Axios boilerplate and the second may end in a JSON blob. `design-guardrails.test.ts` refuses both
in `pages/` and `components/`; hooks and `lib/` follow the same rule. Never hand-roll a regex on
the error body: nested upstream JSON breaks naive patterns (the helper uses
`indexOf('{')` + `slice` + `JSON.parse`).

A status-to-message mapping (`formatTrAuthError` in `lib/errors.ts`, `formatSidecarError` in
`features/sync/sidecar-errors.ts`) runs **before** the helper, so only the unmapped tail falls
through. Those formatters read the status and detail through `getErrorStatus(err)` and
`getErrorDetail(err)` (same file), never an inline `(err as any).response?.status` cast.

The shared Axios client redirects ordinary GET 5xx errors to `/error/500`. Use
`skipGlobalErrorRedirect: true` only for queries whose failure is expected to be
shown inline by the current surface (for example bank institution search inside
the add-account modal). The priced figures of the home page, Accounts, one account and Analysis
keep their page too, with a retry in place: see
[Pages that keep their place on a 5xx](../features/frontend-error-display.md#pages-that-keep-their-place-on-a-5xx)
before adding a read to one of these pages.

### Backend message language

The backend is **English-only** (no i18n layer, apart from the validation messages that
follow `Accept-Language`); messages are fixed where the error is built. User-facing English
must be friendly and free of internals: no upstream error text appended (log it instead), no
French strings reaching the English UI, no PEM/wizard/PKCS#8 jargon for non-operator
audiences. Translation to the user's locale happens **only** on the frontend through
`formatApiError`'s i18n keys; specific backend 4xx reasons pass through verbatim.

Full feature note: [`docs/features/frontend-error-display.md`](../features/frontend-error-display.md).
