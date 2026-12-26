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

Declaring a connector, the administrator's list and the members' own list exist. Signing in and
the sync come next: no connection can be opened yet.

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
| `REMOVED` | the connector is no longer declared, while members still hold a connection to it; `name` is the one it had | declare it again |

Each entry also says how many members hold a connection to the connector (`connections`). A
connector that is not `READY` and has connections carries `name` too: the one those connections
were opened with, which was accepted then. Nothing of a manifest that is refused is ever named.

A connector that is not `READY` is unusable on its own: the others, and Picsou, go on. A manifest
is read again after 10 minutes, a failure after 30 seconds.

Taking a connector out of the declaration deletes nothing: its members' connections are kept,
unused, and their accounts stay as they are. Declared again at the same address and under the
same name, it finds them.

### What a session is bound to

A member's session with a connector is stored encrypted, and remembers the connector it was
opened with: its URL (path included, and which holds no credential) and its name. When either is no longer the one declared, the session is set aside (`isActive: false`,
`SESSION_EXPIRED`) before anything reads it.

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
  default, 300 at most).
- `capabilities.unattendedSync: false` means the scheduled sync skips this connector: it syncs
  only when the member asks. The app says so; the sync button works as for any other.
- `capabilities.logout` changes nothing for the app: removing the connection is always allowed.
- `session` is the object of `GET …/status` below; a member who never connected has
  `{"connected": false, "isActive": false, "syncStatus": "IDLE"}`.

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
only with `FAILED`, and is one of the sixteen codes `sidecar_session` accepts for `EXTERNAL`
(`SidecarBank::External`). `connected: true` with `isActive: false`
means "connect again": the session ended (`SESSION_EXPIRED`, `INVALID_SESSION_STATE`), or the
connector is no longer the one it was opened with (another URL, another name). Nothing signs in
by itself, since a login is never stored.

An id that is not declared is a 404.

### Key files

- `backend-rs/src/config.rs`: `external_connectors`, the declaration and its keys.
- `backend-rs/src/connectors/external/manifest.rs`: the manifest and its rules.
- `backend-rs/src/connectors/external/registry.rs`: the declared connectors, the reading of a
  manifest, the administrator's list.
- `backend-rs/src/connectors/external/connection.rs`: the member's list, the logo, what a session
  is bound to.
- `backend-rs/src/connectors/external/shown.rs`: what the app is shown of a manifest.

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| A key per connector | A third-party container must learn neither the key that protects the sidecars holding bank logins, nor another third party's | One key for all, or `APP_SIDECAR_API_KEY` |
| The URL comes from the environment only | A URL typed in the app, sent by the API or given by a manifest would let a member or a connector make the backend call anything | A URL field in the app |
| A logo sent as bytes, written again by Picsou | A URL would make Picsou or the browser load what a connector chose, and the bytes as sent are a third party's | A URL, or the PNG served as received |
| A wrong connector is data, not an error | An outage of a third-party container must not take the instance down | Failing startup on an unreachable connector |
| The URL and the name a session is bound to are stored in clear | The administrator reads what a kept session was opened with, and the app names a connector that is down | A digest of both, which says nothing to read |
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

## Tests

- `backend-rs/src/config.rs`: `external_connectors_are_declared_with_a_key_each`,
  `a_badly_written_declaration_names_its_variable_and_never_a_key`.
- `backend-rs/src/connectors/external/registry.rs`: startup says a declared connector is
  experimental, a URL that holds a login is refused without being repeated.
- `backend-rs/tests/integration/connectors/external.rs`: a declared connector is listed with
  what its manifest says (read once, then kept); one that is wrong stops no other; a manifest
  outside the contract names its fields; the list is the administrator's.
- `backend-rs/tests/integration/connectors/external_connection.rs`: the list and its form; the logo,
  served by Picsou as a PNG; a session is set aside once its connector is another; a connector no
  longer declared is still shown to the administrator.

## Links

- [The snapshot contract](./snapshot-contract.md) and its ADR,
  [The snapshot contract, version 1](../decisions/2026-12-22-snapshot-contract-v1.md)
- Issue: #1264
