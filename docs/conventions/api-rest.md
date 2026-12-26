# Convention: REST API

## Endpoints

Routes are registered in `backend-rs/src/routes.rs`; the endpoint reference is [`backend-rs/docs/API.md`](../../backend-rs/docs/API.md), updated whenever an endpoint is added or changed.

- **No URL versioning** — all endpoints sit directly under `/api/` without a version segment
- **Naming:** plural resource nouns, e.g. `/api/accounts`, `/api/goals`, `/api/sync`
- **Standard HTTP verbs:** GET (read), POST (create or action), PUT (replace), PATCH (partial update), DELETE (remove)

### Auth

The SPA authenticates with JWTs in **HttpOnly cookies with `SameSite=Lax`**. Access keys, MCP and OAuth2 clients send `Authorization: Bearer` (`backend-rs/src/auth/layer.rs`).

Cookie names, lifetimes and the `Secure` flag (`SECURE_COOKIES`) are in `backend-rs/src/auth/cookies.rs` and `backend-rs/src/config.rs`; the flow is described in [`docs/features/security-cors-cookies.md`](../features/security-cors-cookies.md).

- The auth layer (`backend-rs/src/auth/`) re-issues a fresh access token from a valid `persistent_token` and rotates the persistent token when the current one is presented (theft detection: a re-used old token revokes the family). It also gives handlers the `Auth` extractor.
- **Token version.** The auth layer rejects any access or MCP token whose `tv` claim differs from the user's token version, so a password change invalidates every outstanding token at once (`backend-rs/src/auth/layer.rs`, `backend-rs/src/auth/jwt.rs`).
- **Member-scoped authorization.** Every handler takes the member from `Auth` (the effective `member_id`, with the admin override) and every query filters by `member_id`. Family-shared resources are gated by `SharingSettings` + `SharedResource` (see [`docs/features/multi-account-family.md`](../features/multi-account-family.md)). Never expose data from another member without going through this layer.
- Cookies are `SameSite=Lax` (not `Strict`): Safari iOS dropped Strict cookies on certain navigations. `Lax` alone does not stop CSRF: a page on a sibling subdomain is same-site and gets the cookies on its form POSTs, and many endpoints accept a body-less or multipart POST that needs no CORS preflight.
- **Cross-site request check.** The API chain rejects with 403 (`application/problem+json`) any `POST`/`PUT`/`PATCH`/`DELETE` that carries an auth cookie, no `Authorization` header, and comes from another origin (`Sec-Fetch-Site` other than `same-origin`/`none`, else a foreign `Origin`/`Referer`), unless that origin is on the CORS allow-list. No CSRF token is involved. See [`docs/features/security-cors-cookies.md`](../features/security-cors-cookies.md#csrf--cross-site-request-check).
- **Never change state on `GET`.** The check only covers state-changing methods, and `Lax` cookies ride along on top-level cross-site GET navigations. An action triggered from a redirect (e.g. the bank OAuth callback) is a SPA page that `POST`s to the API.

### Rate limiting

Policies, buckets and budgets are in `backend-rs/src/http/rate_limit.rs`; handlers consume them through `state.limits`.

### Success responses

| Status | Usage |
|--------|-------|
| `200 OK` | GET, PUT, POST (non-creation) |
| `201 Created` | POST that creates a resource |
| `202 Accepted` | POST that queues asynchronous work |
| `204 No Content` | DELETE, logout |

## Error format

All errors use [RFC 7807 ProblemDetail](https://datatracker.ietf.org/doc/html/rfc7807).

```json
{
  "type": "about:blank",
  "title": "Unauthorized",
  "status": 401,
  "detail": "Invalid credentials"
}
```

Validation errors (422) include an `errors` map with field-level messages:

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

Internal errors are never exposed: the client gets a generic 500 (see [error handling](./error-handling.md)).

Domain-specific failures may add a stable machine-readable `code` property.
Clients translate this code and must not infer a cause from localized or
human-readable `detail` text.

## Validation

- A request body implements `Validate` (`backend-rs/src/http/json.rs`): not blank, not null, size, minimum, future date, and so on
- The `Json<T>` extractor runs it before the handler
- Validation failures produce 422 (`AppError::Validation`)
- A business rule is checked in the domain code and answers 400 (`AppError::BadRequest`)

## Pagination

Not used: list endpoints return full arrays (household-scale data).

## JSON configuration

- Dates and timestamps are ISO-8601 strings.
- A `None` field is omitted (`#[serde_with::skip_serializing_none]` on response types).
- Field names are camelCase (`#[serde(rename_all = "camelCase")]`).
- Unknown properties in a request body are ignored, except in a body declared with
  `strict_body!` and read with `parse_strict` (`backend-rs/src/http/json.rs`). There an
  unknown or mistyped field is a 422 whose `errors` key is its path in the document
  (`accounts[0].iban`; `body` for the document itself), and a missing one a 422 keyed by the
  object it is missing from, with a message in English. Text that is not JSON stays a 400. The
  [snapshot hook](../features/snapshot-hook.md) is read that way.

### A nullable field arrives as `undefined`, never as `null`

The backend does not send `"targetPercent": null` — it omits the key. On the TypeScript side that
is `undefined`, so **`x === null` is false for every null the backend ever produces**. Rules:

- **Compare with `== null`** (or `??`) on any field the backend declares nullable. This is the one
  place the codebase prefers loose equality, and it is not a style preference.
- **Write fixtures the way the wire looks.** A test fixture that spells out `targetPercent: null`
  describes the DTO, not the response — it will pass while the browser throws. Omit the key.

Both halves were learned the hard way: `AllocationTrajectory` called `.toFixed()` on an omitted
`targetPercent` and took the whole Analyse → Répartition tab down with a `TypeError`, while every
test stayed green. Quieter cousins in the same payload printed `NaN` in a progress bar and the
literal string `"undefined"` in a form field.

## Don'ts

- **Never build an error response by hand** — return an `AppError`.
- **Keep handlers thin** — they read the request, call the domain code and shape the response.
- **Never return an upstream error or an internal message** — always a problem body through `AppError`.
- **Never bypass member scoping** — never query without filtering by the member `Auth` gives (or the explicit override on family-shared resources).
