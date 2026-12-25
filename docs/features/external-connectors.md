# Feature: Connectors that live outside the repository

> Last updated: 2026-12-24

> **Experimental.** What Picsou asks of a connector (its manifest, its calls, their answers and
> the snapshot) may still change from one release of Picsou to the next with no transition
> period: [what that means](./snapshot-contract.md#experimental). An operator who declares a
> connector checks it against each new release before upgrading.

## Context

Some providers can only be read by a connector their member runs alone, which can never be
published here (#1264). An external connector is a small HTTP service the operator adds beside
Picsou and declares by configuration: nothing of it is built into Picsou, and none of its code
runs in the backend or in the browser. It describes itself with a manifest and answers with the
[snapshot contract](./snapshot-contract.md).

Declaring a connector, the administrator's list, a member's connection (signing in, its
status, removing it), the sync, the instance status and what surrounds the accounts
(`externalSource`, the connection that goes with its last account) exist.

## How it works

### Declaring a connector

```
APP_EXTERNAL_CONNECTORS=my-club=http://my-club-auth:8001,other=https://connector.example
APP_EXTERNAL_CONNECTOR_KEY_MY_CLUB=<at least 32 characters>
APP_EXTERNAL_CONNECTOR_KEY_OTHER=<another key>
```

- An id is 2 to 24 lowercase letters, digits or dashes, starting with a letter. It is part of
  the key of every account the connector writes (`ext_<id>_…`): changing it later starts over.
- Each connector has a key of its own, in `APP_EXTERNAL_CONNECTOR_KEY_<ID>` (the id in capitals,
  dashes as underscores). A third-party container never learns the key of the built-in sidecars
  (`APP_SIDECAR_API_KEY`), nor another connector's. The connector compares it
  with the `X-Picsou-Sidecar-Key` header of every call and answers 401 with
  `{"detail": "UNAUTHORIZED"}` to any other.
- The URL follows the rule of the built-in sidecars: plain `http://` only to the same machine or
  a Compose service name, `https://` for anything else, no credentials, query or fragment. Put no
  secret in its path either: it is stored in clear with each session.

Picsou does not start when the declaration is badly written, and says which variable is wrong,
never its value (neither an URL, which may hold a login, nor what stands in the place of an id):
an entry that is not `<id>=<url>`, a malformed or repeated id, a missing key, a key under 32
characters or with anything but ASCII letters, digits and punctuation, a key equal to
`APP_SIDECAR_API_KEY` or to another connector's, a URL the rule above refuses. That is the only case where a connector stops Picsou.
When at least one connector is declared, startup logs that they are experimental, with their ids.

### What a connector says of itself

Picsou calls `GET /manifest` with the connector's key (`X-Picsou-Sidecar-Key`) and the contract
it speaks (`X-Picsou-Contract-Version`, `X-Picsou-Contract-Revision`). The answer is a strict
document: an unknown field is refused, and every string is plain text that Picsou renders with
its own components.

| Field | | Notes |
|---|---|---|
| `contractVersion` | required | `1` |
| `name` | required | at most 40 characters; shown in the app and on the accounts; never the name of a built-in connector |
| `version` | optional | the connector's own version, shown to the administrator |
| `description` | optional | `{"en": "…", "fr": "…", "de": "…", "es": "…"}`, `en` required, 200 characters each |
| `category` | required | `banks`, `investing` or `cryptoAndWealth` |
| `keywords` | optional | at most 10 |
| `color` | optional | `#rrggbb`, the colour of a new account |
| `logo`, `logoDark` | optional | the connector's mark and the same mark drawn for a dark background: a PNG in base64, 32 to 256 pixels a side, 48 KB at most, never a URL (see [The connector's logo](#the-connectors-logo)); `logoDark` only with `logo` |
| `accountTypes` | required | the types its snapshots may hold, among those of the snapshot contract: at least one, each once |
| `login.type` | required | `form`, the only way to sign in this version drives |
| `login.notice` | optional | a text above the form, 500 characters |
| `login.fields[]` | required | 1 to 6: `id`, `type` (`text`, `email`, `password`, `tel`, `numeric`, `select`), `label`, and optionally `hint`, `required`, `minLength`, `maxLength` (1000 at most), `options[]` for a `select`, each value once and within the two lengths |
| `login.secondFactors[]` | optional | at most 4: `id`, `type` (`code` or `app`), `label`, and optionally `hint`, `length`, `numeric` |
| `capabilities` | optional | `transactions`, `logout`, `unattendedSync` |
| `timeouts` | optional | `initiateSeconds` (1 to 180), `completeSeconds` (1 to 300), `syncSeconds` (1 to 600) |

An `id` of a field is 1 to 30 letters or digits and starts with a lowercase letter; one of a second
factor is 1 to 30 capital letters, digits or `_` and starts with a letter. A `version` has at most 20
characters, a keyword 30, a label and an option's value 60, a `hint` 200. A `select` has 1 to 30
options, the `length` of a code is 1 to 12. Left out, `required`, `numeric` and every capability are
false, `initiateSeconds` and `completeSeconds` are 120 and `syncSeconds` 300.

### The connector's logo

A manifest may carry the connector's mark, `logo`, and the same mark drawn for a dark
background, `logoDark`: the bytes of a PNG in base64, never a URL, so no browser loads an image
from a host a connector chose. They are read with the manifest, by the rules of every logo a
source sends (`connectors::snapshot::logo`): a PNG by its signature and nothing else, so never
an SVG; 48 KB at most; 32 to 256 pixels a side, read from the header before anything is
decoded; decoded with its allocations capped; then written again as a plain PNG. A logo that
breaks one of them makes the manifest `MANIFEST_INVALID`, the field named, like any other field.

The PNG written again is kept in memory beside the manifest, as long as the manifest is, and
`GET /api/external-connectors/{id}/logo` serves it to a signed-in member (`?variant=dark` for
the dark one, which falls back to the light one). The answer is always `image/png` with
`X-Content-Type-Options: nosniff`, carries an `ETag` of its bytes and `Cache-Control: private,
no-cache`: a browser asks again and is answered 304 until the connector changes its mark. A
connector that is not ready, or sent no logo, answers 404. The list of connectors says
`"logo": {"dark": true}` when there is one to load, never the bytes.

### What the administrator sees

`GET /api/admin/external-connectors` lists every declared connector:

| `status` | What happened | What to do |
|---|---|---|
| `READY` | the manifest is inside the contract; `name` and `version` are shown | nothing |
| `UNREACHABLE` | no answer in 5 s, a redirect, or an answer that is not a 200 | check that the container runs and the URL is right |
| `UNAUTHORIZED` | the connector answered 401: it refused its key | give both sides the same key |
| `INCOMPATIBLE` | it speaks another `contractVersion` | update the connector or Picsou |
| `MANIFEST_INVALID` | its manifest breaks the contract; `errors` names each field | fix the connector |
| `REMOVED` | the connector is no longer declared, while members still hold a connection to it; `name` is the one it had | declare it again, or remove what it left (below) |

Each entry also says how many members hold a connection to the connector (`connections`). A
connector that is not `READY` and has connections carries `name` too: the one those connections
were opened with, which was accepted then. Nothing of a manifest that is refused is ever named.

A connector that is not `READY` is unusable on its own: the others, and Picsou, go on. A manifest
is read again after 10 minutes, a failure after 30 seconds.

Taking a connector out of the declaration deletes nothing: its members' connections are kept,
unused, and their accounts stay as they are. Declared again at the same address and under the
same name, it finds them. `DELETE /api/admin/external-connectors/{id}/sessions` forgets them
(`204`); it answers `409` for a connector that is still declared, whose connections are each
member's to remove.

### What Picsou asks of a connector

Each call is a `POST` with a JSON body, the key and the contract's two headers. An unknown field of a
body is to be ignored. A failure is `{"detail": "<CODE>"}`, a code of [the table below](#the-api-the-app-builds-on)
but the two Picsou alone answers, `CONNECTOR_UNAVAILABLE` and `SIDECAR_UNAUTHORIZED`,
with any 4xx or 5xx status; text beside it is never shown.

| Call | Body | Answer |
|---|---|---|
| `/initiate` | `{"fields": {"<id>": "<value>"}, "locale": "fr"}` | `{"mfaRequired": false, "sessionState": "…"}`, or `{"mfaRequired": true, "processId": "…", "mfaType": "<id of a second factor>"}`, a `processId` of at most 200 bytes |
| `/complete` | `{"processId": "…", "code": "…"}`, `code` absent for an `app` factor | `{"sessionState": "…"}` |
| `/logout` | `{"sessionState": "…"}` | any 2xx, within 10 seconds, past which a new sign-in no longer waits for it; asked only with `capabilities.logout` |
| `/sync` | `{"sessionState": "…"}` | `{"sessionState": "…", "snapshot": {…}}`, the [snapshot](./snapshot-contract.md) |

### What is kept of a sign-in, and what is not

- What a member types in the form goes to the connector in the body of one call and nowhere
  else: it is neither stored nor logged, and nothing signs in again by itself. A connection
  whose session ended waits for its member.
- The session the connector opens is an opaque string of at most 256 KB, stored encrypted with
  the key every session is, and sent back to that connector only.
- A session remembers the connector it was opened with: its URL (path included, and which
  holds no credential) and its name. When either is no longer the one declared, the
  session is set aside (`isActive: false`, `SESSION_EXPIRED`) before anything reads it, and is
  never sent to what took the connector's place, not even to sign out. A new name is seen when the
  manifest is read again, 10 minutes later at most: an operator who puts another connector at
  the same URL gives it another key, which it then has to accept.
- A session opened while its connection was being removed is signed out at the connector, when it
  says it can. One that a newer sign-in took the place of is only forgotten: a connector may
  answer the same session to both. For the same reason no sign-out is sent once the member
  started to sign in again, even when that sign-in then fails: the session removed ends by itself
  at the provider. A new sign-in waits for a sign-out on its way, 10 seconds at most.
- No log quotes an answer of a connector, and no answer of Picsou repeats one: an error is one
  of the contract's codes, worded by Picsou. A connector that repeats a password in an error
  reaches neither a log nor the app.
- The id of a sign-in in progress (`processId`) is Picsou's own; the connector's never leaves
  the backend. It is kept in memory for 15 minutes, for the member who started it alone: a
  restart ends the sign-ins in progress.

### What a sync reads and writes

A sync is queued when a sign-in opens a session, when the member asks (`POST …/sync`) and by
the scheduled sync, after the built-in sources and in the order of the declaration, for the
connectors whose manifest says `unattendedSync`. Each connector has a queue of its own: two
syncs of one connector never overlap, and a slow connector holds nobody else back.

- Picsou calls `POST /sync` with `{"sessionState": "…"}` and nothing else, for `syncSeconds`
  at most (300 by default, 600 at most). The call is never replayed.
- The answer is `{"sessionState": "…", "snapshot": {…}}`. The session, when there is one (256
  KB at most), is stored first: a snapshot that is refused does not cost the member a sign-in.
- The snapshot is the document of the [snapshot contract](./snapshot-contract.md), read by the
  reader of the [snapshot hook](./snapshot-hook.md) and written by the same code, under
  `ext_<id>_` for the member whose session it is. A connector writes nothing a script could
  not, and nothing outside its own accounts of that member. It is 2 MB at most.
- Two rules come from the manifest: an account whose type is not in `accountTypes`, or
  operations when `capabilities.transactions` is not true, refuse the whole snapshot.
- All or nothing: a snapshot that says it is partial, whose figures do not add up
  (`PORTFOLIO_INCOMPLETE`), or that breaks the contract or the manifest (`INVALID_DATA`), writes
  nothing. The sync then reads `FAILED` with that code, and the connection stays usable.
- A session is only ever sent to the connector it was opened with: one whose connector is
  another is set aside before a sync is queued, and again when the sync starts.
- `SESSION_EXPIRED` and `INVALID_SESSION_STATE` end the connection (`isActive: false`) until
  the member signs in again. No other code does.
- A log says the code of a failed sync and, for a snapshot whose values break the contract, the
  paths of the fields at fault (`accounts[0].holdings[2].value`): never a value, never the
  connector's own words. A document that cannot be read at all (an unknown field, a wrong type)
  is `INVALID_DATA` and nothing more: validate it where it is written.
- A sync a restart interrupted reads `FAILED` at the next start, and can be asked again.

### The API the app builds on

All under `/api/external-connectors`, with the session cookie, for the signed-in member. An id
that is not declared is a 404. Fields that are `null` are left out, as everywhere.

**`GET /api/external-connectors`**: the declared connectors, each with what the app needs to
show it, and the member's own connection.

```json
[
  {
    "id": "my-club",
    "status": "READY",
    "name": "My Club",
    "description": { "en": "Positions held through My Club.", "fr": "Participations via My Club." },
    "category": "investing",
    "keywords": ["club", "private equity"],
    "color": "#0f766e",
    "login": {
      "notice": { "en": "Use the e-mail and password of your My Club account." },
      "fields": [
        { "id": "email", "type": "email", "label": { "en": "E-mail" }, "required": true, "maxLength": 254 },
        { "id": "password", "type": "password", "label": { "en": "Password", "fr": "Mot de passe" }, "required": true }
      ],
      "secondFactors": [
        { "id": "OTP", "type": "code", "label": { "en": "Code received by e-mail" }, "length": 6, "numeric": true }
      ]
    },
    "capabilities": { "transactions": true, "logout": true, "unattendedSync": true },
    "completeSeconds": 120,
    "session": { "connected": true, "isActive": true, "syncStatus": "SUCCESS",
                 "lastSuccessfulSyncAt": "2026-12-22T08:05:12Z" }
  },
  { "id": "other", "status": "UNAVAILABLE", "name": "Other Club",
    "session": { "connected": true, "isActive": true, "syncStatus": "SUCCESS" } },
  { "id": "third", "status": "UNAVAILABLE", "session": { "connected": false, "isActive": false, "syncStatus": "IDLE" } }
]
```

- `status` is `READY` or `UNAVAILABLE`. A member is not told why a connector is unavailable (the
  administrator's list says). Only `id`, `status` and `session` are present then, plus `name`
  when the member has a connection: the name the connector had when it was opened, which is
  stored with it. The app offers nothing but removing the connection.
- A text is an object by language (`en` always, `fr`, `de`, `es` when the connector gives them):
  the app picks the member's language, else `en`, and renders it as plain text.
- `login.fields[].type` is `text`, `email`, `password`, `tel`, `numeric` or `select` (then with
  `options: [{ "value": "…", "label": {…} }]`). `required`, `minLength`, `maxLength` and `hint`
  are optional. A `password` field is never prefilled nor echoed.
- `login.secondFactors[].type` is `code` (a field of `length` characters, digits only when
  `numeric`) or `app` (nothing to type: the member approves on their phone).
- `completeSeconds` is how long a second factor may take (the connector's own limit, 120 by
  default, 300 at most): see `auth/complete`.
- `capabilities.unattendedSync: false` means the scheduled sync skips this connector: it syncs
  only when the member asks. The app says so; the sync button works as for any other.
- `capabilities.logout` changes nothing for the app: removing the connection is always allowed.
- `session` is the object of `GET …/status` below; a member who never connected has
  `{"connected": false, "isActive": false, "syncStatus": "IDLE"}`.
- "Sync all" needs no field of an account: it syncs each entry of this list that is `READY` with
  `session.connected` and `session.isActive`.

**`POST /api/external-connectors/{id}/auth`**: signs in with the values of the form.

```json
{ "fields": { "email": "ada@example.org", "password": "…" } }
```

- Every value of `fields` is a JSON string, a `numeric` field and a `select` (the `value` of the
  chosen option) included. Values are sent as typed, not trimmed.
- An optional field left empty is left out; `""` reads the same. A required one that is missing
  or `""`, a value outside `minLength`/`maxLength` or a `select` value that is not one of its
  options is a 422 whose `errors` key is `fields.<id>`. An id the form does not have is reported on
  `fields`, without its name.
- A `select` has 1 to 30 options and no default: the app starts on an empty choice.
- A new `POST …/auth` replaces the member's sign-in in progress with this connector: the earlier
  `processId` then answers `AUTH_ATTEMPT_EXPIRED`, and an earlier call still waiting for the
  connector stores nothing when it ends. Abandoning one needs no call.
- Each `POST …/auth` sent to the connector counts in the sign-in budget (3 in 15 minutes per
  address and connector), whether it replaces an attempt or not; a form that is refused does not; `auth/complete` has a budget of its own (10 in 15
  minutes).

It answers `200` with either

```json
{ "mfaRequired": false }
```

(the connection is stored and its first sync queued at once: the status reads `connected`,
`isActive` and `QUEUED` from that moment), or

```json
{ "mfaRequired": true, "processId": "b7c0…", "mfaType": "OTP" }
```

where `mfaType` is the `id` of one of `login.secondFactors`: the app shows that step.

**`POST /api/external-connectors/{id}/auth/complete`**: finishes a sign-in that asked for a
second factor.

```json
{ "processId": "b7c0…", "code": "123456" }
```

`code` is left out for an `app` factor: the call then stays open until the member approves, up
to `completeSeconds`. It answers `200` with the status below.

- A `code` is 1 to 64 characters. When the factor gives a `length`, the app asks for exactly
  that many; without one it asks for 1 to 12. `numeric` is false unless the factor says true.
  Whether the code is the right one is the connector's answer (`INVALID_OTP`).
- The sign-in is finished on the server whether or not the app is still listening, up to 5 seconds
  after `completeSeconds`. If the request is lost (a phone that slept), the app polls the status:
  an `isActive` that turns true says the member is signed in. It says nothing when it was true
  before, and neither does `connected`, true for a session that is over: the app then waits for
  another `lastSyncStartedAt`, or until that time has passed.
- One call at a time: a second one while the connector is being asked answers `RATE_LIMITED` and
  changes nothing.

**`GET /api/external-connectors/{id}/status`** answers for any declared connector, `READY` or
not: it reads what is stored.

```json
{
  "connected": true,
  "isActive": true,
  "syncStatus": "FAILED",
  "lastSyncStartedAt": "2026-12-22T08:05:00Z",
  "lastSyncCompletedAt": "2026-12-22T08:05:09Z",
  "lastSuccessfulSyncAt": "2026-12-21T08:05:12Z",
  "lastSyncError": "UPSTREAM_UNAVAILABLE"
}
```

`connected` says a connection is stored, usable or not; `isActive` that it can be used.
`syncStatus` is `IDLE`, `QUEUED`, `RUNNING`, `SUCCESS` or `FAILED`; `lastSyncError` is present
only with `FAILED`, and is one of the codes below. `connected: true` with `isActive: false`
means "connect again": the session ended (`SESSION_EXPIRED`, `INVALID_SESSION_STATE`), or the
connector is no longer the one it was opened with (another URL, another name). Nothing signs in
by itself, since a login is never stored.

**`POST /api/external-connectors/{id}/sync`** queues a sync and answers `202` with the status;
poll the status until it leaves `QUEUED` and `RUNNING`.

**`DELETE /api/external-connectors/{id}/session`** forgets the connection and answers `204`,
whether or not one existed, whatever the connector's `status` and whether or not it declares
`logout`. The accounts stay, like those of any removed connection.

**Accounts.** An account written by an external connector, or pushed by a script, carries
`"externalSource": "my-club"` in the accounts API (the connector's id, or the script's
`source`), read from the account's stored key. The field is absent on every other account, and
on one its member keeps by hand since.

**Deleting the last account.** Deleting the member's last account of a connector removes the
connection with it, as for a built-in connector: `GET /api/accounts/{id}/deletion-impact`
announces it (`removesConnection`, with the connector's name as `connectionLabel`), the
sign-ins on their way are voided, and the connector is asked to sign out once the deletion is
committed, when it says it can. Accounts a script pushed have no connection: nothing is
announced and nothing removed.

**The snapshot hook.** A script cannot push under the id of a declared connector
(`422`, `errors.source`): it would write into the accounts that connector syncs.

**Assistants.** `get_sync_status` has one line per connector the member holds a connection
with, under the source a sync names it by (`ext-<id>`), after the built-in sources:
`CONNECTED`, `QUEUED`, `RUNNING`, `FAILED` with its code, or `NEEDS_REAUTH`. A connector the
member never connected to has no line.

**Instance status.** A declared connector that at least one member is connected to, and that is
not `READY`, is an issue of `GET /api/admin/instance-status`, with `sidecar` set to its id and
`name` to the name its members' connections kept:
`CONNECTOR_UNREACHABLE`, `CONNECTOR_UNAUTHORIZED`, `CONNECTOR_INCOMPATIBLE` or
`CONNECTOR_MANIFEST_INVALID`. A connector nobody uses raises none.

**Errors** are the usual problem body. One with a `code` is to be translated by the app, with
the connector's `name` in the sentence; `detail` is an English diagnostic, never text from the
connector.

```json
{ "type": "about:blank", "title": "Unprocessable Entity", "status": 422, "code": "INVALID_OTP",
  "detail": "The connector's provider rejected the verification code" }
```

| Status | `code` | When |
|---|---|---|
| 404 | | the id is not declared |
| 422 | `errors` map, no code | a value of `fields` breaks the form (`errors["fields.email"]`), or a required one is missing |
| 422 | `CONNECTOR_UNAVAILABLE` | the connector is not `READY` |
| 422 | `INVALID_CREDENTIALS` | the provider refused the login: back to the form |
| 422 | `INVALID_OTP` | wrong code: the same `processId` can try again, as after `RATE_LIMITED`, `UPSTREAM_UNAVAILABLE` and `INTERNAL_ERROR`; any other refusal ends the attempt |
| 422 | `AUTH_ATTEMPT_EXPIRED` | the `processId` is unknown or too old, or the connection was removed while the sign-in was on its way: back to the form |
| 422 | `APP_VALIDATION_TIMEOUT`, `APP_VALIDATION_CANCELLED` | nobody approved in the app, or it was refused |
| 422 | `MFA_TYPE_UNSUPPORTED` | the provider asked for a second factor the connector cannot drive |
| 422 | `ACTION_REQUIRED` | something only the member can accept on the provider's site |
| 422 | `CAPTCHA_BLOCKED`, `RATE_LIMITED` | the provider refused for now: do not retry by itself |
| 422 | `SESSION_EXPIRED`, `INVALID_SESSION_STATE` | the stored connection is no longer usable: connect again |
| 422 | `PORTFOLIO_INCOMPLETE`, `UPSTREAM_FORMAT_CHANGED`, `INVALID_DATA` | the sync could not be trusted: nothing was written |
| 422 | `UPSTREAM_UNAVAILABLE`, `INTERNAL_ERROR` | the provider or the connector is down: try later |
| 422 | `SIDECAR_UNAUTHORIZED` | a deployment fault (the key): tell the administrator |
| 429 | | too many sign-ins, completions or syncs; `Retry-After` gives the seconds to wait |

The codes of the last sync (`lastSyncError`) are the same ones, `CONNECTOR_UNAVAILABLE` and
`SIDECAR_UNAUTHORIZED` excepted.

### Key files

- `backend-rs/src/config.rs`: `external_connectors`, the declaration and its keys.
- `backend-rs/src/connectors/external/manifest.rs`: the manifest and its rules.
- `backend-rs/src/connectors/external/sync.rs`: the sync of a connector, on the template the
  built-in connectors run on (`connectors::sidecar::template`), and its scheduled run.
- `backend-rs/src/connectors/external/registry.rs`: the declared connectors, the reading of a
  manifest, the administrator's list.
- `backend-rs/src/connectors/external/connection.rs`: the member's routes, the sign-ins in
  progress, what a session is bound to.
- `backend-rs/src/connectors/external/shown.rs`: what the app is shown of a manifest.
- `backend-rs/src/connectors/sidecar/client.rs`: `SidecarClient::external`, the shared sidecar
  client with a connector's own URL and key, and logs that quote nothing.

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| A key per connector | A third-party container must learn neither the key that protects the sidecars holding bank logins, nor another third party's | One key for all, or `APP_SIDECAR_API_KEY` |
| The URL comes from the environment only | A URL typed in the app, sent by the API or given by a manifest would let a member or a connector make the backend call anything | A URL field in the app |
| A logo sent as bytes, written again by Picsou | A URL would make Picsou or the browser load what a connector chose, and the bytes as sent are a third party's | A URL, or the PNG served as received |
| A wrong connector is data, not an error | An outage of a third-party container must not take the instance down | Failing startup on an unreachable connector |
| The URL and the name a session is bound to are stored in clear | The administrator reads what a kept session was opened with, and the app names a connector that is down | A digest of both, which says nothing to read |
| A sign-in runs to its end once the connector is called | A member who closes the app while approving on their phone is signed in all the same, as the member they were when they asked | Dropping the call with its request, which loses a session the provider opened |
| The app is shown a projection of the manifest, written field by field | A field added to the manifest later reaches a browser only once it is listed | Serializing the manifest as read |

## Gotchas / Pitfalls

- Redirects are never followed: a connector behind one is `UNREACHABLE`.
- A manifest over 160 KB is `MANIFEST_INVALID`: its fields, and two logos.
- Nothing of a manifest is shown before it is accepted, its name included: a refusal names the
  contract's fields, and neither quotes a value nor names a field the contract does not have.
- A text of a manifest holds no control, zero-width or direction character: a name must not look
  like a built-in connector's without being it.
- `GET …/status` never calls the connector: a change of name is seen at the next read of the
  manifest (the list, a sign-in), a change of URL at once.
- The sign-in budgets are kept by address and connector, so one connector's refusals do not
  lock a member out of another.
- A value the form refuses is named by its field id (`fields.email`); a field the form does not
  have is reported on `fields`, without its name, and a body of another shape is a bare `400`:
  nothing a member typed is repeated.
- The language sent to the connector (`locale`) is the first of `Accept-Language` when it is
  `en`, `fr`, `de` or `es`, else `en`.

## Tests

- `backend-rs/src/config.rs`: `external_connectors_are_declared_with_a_key_each`,
  `a_badly_written_declaration_names_its_variable_and_never_a_key`.
- `backend-rs/src/connectors/external/registry.rs`: startup says a declared connector is
  experimental, a URL that holds a login is refused without being repeated.
- `backend-rs/tests/integration/connectors/external.rs`: a declared connector is listed with
  what its manifest says (read once, then kept); one that is wrong stops no other; a manifest
  outside the contract names its fields; the list is the administrator's.
- `backend-rs/src/connectors/external/registry.rs`: the reference connector's manifest
  (`services/example-auth/manifest.json`) is inside the contract.
- `backend-rs/tests/integration/connectors/external_connection.rs`: the list and its form; a
  sign-in stores a session bound to its connector; a value the form refuses never reaches the
  connector; a second factor is finished by the member who started it;
  `no_secret_reaches_a_log_or_an_answer` (a connector that repeats the password, the code and
  the session); `two_members_and_two_connectors_never_cross`; a deleted member leaves no
  session; a connector no longer declared keeps its sessions for the administrator to remove; a
  session is set aside once its connector is another;
  `an_approval_that_comes_late_signs_in_the_member_who_asked`; removing a connection wins over
  a sign-in on its way; sign-ins are limited by address and connector.
- `backend-rs/tests/integration/connectors/external_sync.rs`: a sign-in queues a first sync
  that writes the member's accounts, and asking again changes nothing; a sync writes only the
  accounts of its connector and its member; a snapshot that cannot be trusted writes nothing
  and keeps the renewed session; a position no market quotes keeps the value the connector
  gave; the daily sync runs only the connectors whose manifest allows it; a session is only
  ever sent to the connector it was opened with; a connector that is not ready syncs nothing,
  and syncs are limited; a connector in use that is not ready is an issue of the instance,
  named as its members know it.
- `backend-rs/tests/integration/connectors/external_accounts.rs`: an account says which
  connector feeds it and no other account does; deleting the last account of a connector
  removes its connection and asks the connector to sign out; a script's accounts have no
  connection to remove; the hook refuses the id of a declared connector; an assistant reads
  the state of the connectors the member uses.
- `services/example-auth/test_contract.py`: the reference connector keeps the contract from
  the sidecar's side ([the kit](./external-connector-kit.md)).

## Links

- [Writing an external connector (the sidecar kit)](./external-connector-kit.md)
- [The snapshot contract](./snapshot-contract.md) and its ADR,
  [The snapshot contract, version 1](../decisions/2026-12-22-snapshot-contract-v1.md)
- Issue: #1264
