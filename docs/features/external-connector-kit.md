# Feature: Writing an external connector (the sidecar kit)

> Last updated: 2026-12-24

> **Experimental.** The contract a connector answers may still change from one release of Picsou
> to the next with no transition period: [what that means](./snapshot-contract.md#experimental).
> The kit and the reference connector follow it in the same release: build your connector on
> the base image of the Picsou it runs beside, run the contract test again when you upgrade,
> and read the changelog first.

## Context

A [connector that lives outside the repository](./external-connectors.md) is a small HTTP
service: Picsou calls it, it reads a provider and answers the
[snapshot contract](./snapshot-contract.md). The kit is what the repository gives to write
one in Python: the contract as models, a contract test, and a reference connector to copy.
The contract itself is HTTP and JSON; another language works, without the kit.

## How it works

### Write your own connector

1. **Copy `services/example-auth`** into a folder of your own, outside this repository. It is a
   complete connector for a provider that does not exist: keep its shape, replace its data.

   | File | What to do with it |
   |---|---|
   | `manifest.json` | your connector's name, the fields of its sign-in form, the account types it sends ([the fields](./external-connectors.md#what-a-connector-says-of-itself)) |
   | `main.py` | the routes: replace the invented checks with calls to your provider |
   | `snapshot.py` | from your provider's answers to the snapshot: most of your code goes here |
   | `provider.json` | a made-up answer of the provider, for the tests: replace it with yours, invented too |
   | `test_main.py` | what this connector answers, figure by figure: rewrite it for your provider, or delete it |
   | `test_contract.py` | binds the contract test to your app: keep it, change `login` and `code`, and once `main.py` calls your provider, replace those calls with your fixtures in `setUp` (call `super().setUp()` first): no test may reach a real provider |
   | `Dockerfile` | builds on the shared base image, which holds Python, the pinned libraries and the kit |

2. **Answer the calls.** Each carries `X-Picsou-Sidecar-Key` (checked for you by the kit),
   `X-Picsou-Contract-Version` and `X-Picsou-Contract-Revision`. Picsou reads the manifest,
   signs in (`/initiate`, `/complete`), syncs (`/sync`) and signs out (`/logout`).

   | Call | Receives | Answers |
   |---|---|---|
   | `GET /manifest` | | the manifest (served by `create_connector_app`) |
   | `POST /initiate` | `{"fields": {"<field id>": "<value>"}, "locale": "fr"}` (the member's language: `en`, `fr`, `de` or `es`) | `{"mfaRequired": false, "sessionState": "…"}`, or `{"mfaRequired": true, "processId": "…", "mfaType": "<second factor id>"}` |
   | `POST /complete` | `{"processId": "…", "code": "…"}` (`code` absent for an approval in an app) | `{"sessionState": "…"}` |
   | `POST /sync` | `{"sessionState": "…"}` | `{"sessionState": "…", "snapshot": {…}}` |
   | `POST /logout` | `{"sessionState": "…"}` | any 2xx, within 10 seconds; only called when the manifest says `capabilities.logout` |

   `sessionState` is yours: a string holding what lets you in again (cookies, a token), which
   Picsou stores encrypted and hands back untouched. `encode_session` and `decode_session`
   write and read one. Never put the login in it: Picsou never stores a login, and a session
   that is over is answered `SESSION_EXPIRED` so that the member signs in again. Wrap even a
   bare token of the provider this way: a string you never wrote must be told from a session
   that expired.

3. **Build the snapshot with the models** (`Snapshot`, `Account`, `Holding`, `Operation` in
   `picsou_sidecar.external`). They follow Picsou's rules, a little more strictly, and the rules
   that surprise are:
   - an amount is a decimal string (`"1234.56"`), built with `Decimal`, never a float;
   - an id is the provider's own and stable: Picsou knows an account, a position and an
     operation by it from one sync to the next;
   - `holdings=None` says "not read", `holdings=[]` says "holds nothing" and empties the account;
   - a position states its cost once, `pnl` or `average_buy_in`; with neither, leave both out;
   - positions and cash must make the balance (`Snapshot.refusal()` says when they do not);
   - when anything could not be read, answer `PORTFOLIO_INCOMPLETE`: a partial snapshot would
     replace a good state with a wrong one.

   **Send everything the provider knows.** Each of these is optional, and one left out blocks
   nothing and erases nothing: Picsou keeps what it has, and what the member typed always wins.
   `services/example-auth/snapshot.py` uses every one of them.

   | What | Model | Notes |
   |---|---|---|
   | Trades | `Operation(type="BUY" \| "SELL", holding_id=…, quantity=…, unit_price=…, fees=…)` | on the account that holds the position; they change no position |
   | What a position paid or cost | `Operation(type="DIVIDEND" \| "INTEREST" \| "TAX" \| "FEE", holding_id=…)` | on the account that holds the position; `holding_id` is optional. Cash paid in or taken out is a `TRANSFER` |
   | Past days | `Account(history=[Point(date=…, balance=…, invested=…)])` | before today; a statement the member typed is never touched |
   | The day an account was opened | `Account(opened_at=…)` | kept only when Picsou has none |
   | A balance in another currency | `Account(currency="USD", balance=…)` | only an account that is a balance alone: no positions, operations or past days; Picsou converts it |
   | Where a position belongs | `Holding(sector=…)` or `sectors=[Weight(…)]`, `country=…` or `countries=[Weight(…)]`, `wealth_tier=…` | Picsou's codes (`SECTORS`); sector and country are written for a position no market quotes |
   | A position's logo | `Holding(logo=png_logo(bytes), logo_dark=…)` | written for a position no market quotes |
   | The connector's logo | `logo` and `logoDark` in `manifest.json` | shown on the Connections page |
   | More account types | `LIVRET_A`, `LDDS`, `LEP`, `LIVRET_JEUNE`, `PEL`, `CEL`, `EMPLOYEE_SAVINGS` | the savings books read like `SAVINGS`; employee savings may hold positions |

   **A logo is bytes, never a URL.** Picsou reads a PNG and nothing else, 32 to 256 pixels a
   side and 48 KB at most, decodes it, writes it again and serves that from its own origin.
   `png_logo(bytes)` gives the text a `logo` field takes and raises when the image is outside
   those limits (Picsou may still refuse one whose pixels it cannot decode). A snapshot carries at most 100 images, a dark one counted apart, and 2 MB in all:
   leave out the logos beyond. Picsou keeps the ones it has, so another sync may send others;
   the reference connector sends the first hundred and never the rest. Convert any other format when you build the connector, not at each sync:

   ```bash
   magick logo.svg -background none -resize 128x128 -strip logo.png   # ImageMagick
   python -c "import base64,sys; print(base64.b64encode(open(sys.argv[1],'rb').read()).decode())" logo.png
   ```

   On a listed position (one with an `isin` or a `ticker`), a `wealth_tier` is written, while a
   sector, a country and a logo are accepted and left out: they are Picsou's own for every
   member who holds the instrument.

4. **Fail with a code, never a sentence**: `raise error(INVALID_CREDENTIALS)`. Picsou shows its
   own words for each code, and nothing a connector writes.

   | Code | When |
   |---|---|
   | `INVALID_CREDENTIALS`, `INVALID_OTP` | the provider refused the login, or the code (the same `processId` may try again) |
   | `AUTH_ATTEMPT_EXPIRED` | the `processId` is unknown, used or too old |
   | `APP_VALIDATION_TIMEOUT`, `APP_VALIDATION_CANCELLED` | nobody approved in the provider's app, or it was refused |
   | `MFA_TYPE_UNSUPPORTED`, `ACTION_REQUIRED` | a second factor you do not drive; something only the member can accept on the provider's site |
   | `CAPTCHA_BLOCKED`, `RATE_LIMITED` | the provider refuses for now; Picsou does not retry by itself |
   | `SESSION_EXPIRED`, `INVALID_SESSION_STATE` | the session is over; the `sessionState` is not one you wrote |
   | `PORTFOLIO_INCOMPLETE`, `UPSTREAM_FORMAT_CHANGED`, `INVALID_DATA` | the read was partial; the provider changed; the data cannot be trusted |
   | `UPSTREAM_UNAVAILABLE`, `INTERNAL_ERROR` | the provider is down; the connector failed (answered for you on an exception) |

5. **Run the contract test.** `test_contract.py` binds `ExternalConnectorContract` to your app
   with the login that opens your fixtures. It checks the manifest, the answers to a malformed
   body and to a session you did not write, that your fixtures sync into a snapshot Picsou
   would write, and that no value of the login, right or wrong, comes back in an answer, a
   log line or a session.
   The test helper is not in the base image: mount `services/base/picsou_sidecar/contract.py`
   from a checkout of this repository, as `make test-sidecar` does.

   ```bash
   # $RELEASE is the image tag your instance runs, $PICSOU a checkout of the same release: the
   # contract may change between two.
   docker build -t my-club-auth --build-arg SIDECAR_BASE=ghcr.io/cloeille/picsou-finance/sidecar-python:$RELEASE .
   docker run --rm --entrypoint python -e APP_SIDECAR_API_KEY=test-key \
     -v "$PICSOU/services/base/picsou_sidecar/contract.py:/opt/sidecar-base/lib/picsou_sidecar/contract.py:ro" \
     -v "$PWD:/src:ro" -w /src my-club-auth -m unittest discover -v
   ```

6. **Declare it to Picsou**, in the `.env` of your instance and a Compose override beside it:

   ```
   APP_EXTERNAL_CONNECTORS=my-club=http://my-club-auth:8001
   APP_EXTERNAL_CONNECTOR_KEY_MY_CLUB=<at least 32 characters, used nowhere else>
   ```

   ```yaml
   services:
     my-club-auth:
       image: my-club-auth
       restart: unless-stopped
       cap_drop: ["ALL"]
       security_opt: ["no-new-privileges:true"]
       environment:
         APP_SIDECAR_API_KEY: ${APP_EXTERNAL_CONNECTOR_KEY_MY_CLUB}
   ```

   The administrator's list (`GET /api/admin/external-connectors`) then says `READY`, or what
   is wrong.

### What stays out of a connector

- Real data, anywhere a file is kept: fixtures, tests and logs hold invented values only.
- Logged values: `httpx` logs the URL of every request, token included, unless
  `configure_logging(…, quiet=("httpx", "httpcore"))` keeps it quiet. Log what happened and the type of an error, never a login, a session, an
  amount or an answer of the provider. The models leave inputs out of the message of their
  errors (`str(error)`); `error.errors()` still holds them.
- The reference connector itself: its image is never published and no Compose file or chart
  starts it. Build it yourself to try the contract (`make test-sidecar SIDECAR=example-auth`).

### Key files

- `services/base/picsou_sidecar/external.py`: the models, the error codes, `error`,
  `encode_session`, `decode_session`, `create_connector_app`.
- `services/base/picsou_sidecar/contract.py`: `ExternalConnectorContract`.
- `services/example-auth/`: the reference connector. The backend reads its `manifest.json`
  in a test of its own: the file stays where it is.
- `.github/scripts/sidecars.py`: `REFERENCE_ONLY`, tested and never published.

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Models that follow the backend's rules and err on the strict side (no unknown field, no coercion) | A mistake fails in the connector's own tests, not in a member's sync | Loose models, and Picsou's 422 as the only check |
| Amounts and dates stay strings in the models | The document sent is the one checked: nothing is formatted again on the way out | `Decimal` and `date` fields with serializers |
| The bodies Picsou sends are read loosely (an unknown field is ignored) | A later revision may add a field to a call without breaking every connector | Refusing them, as the answers are |
| The contract test asks for the login of the connector's fixtures | It then drives the real routes end to end, sign-in included | A snapshot file checked on its own |
| The reference connector is in the CI inventory, out of the publish matrix | Its tests keep the contract honest from the sidecar's side; an image of invented data has no user | A folder without a Dockerfile, which nothing would build |

## Gotchas / Pitfalls

- The models do not make the checks that need Picsou: a `name` that is a built-in connector's,
  positions already stored for an account sent without `holdings`. Picsou's answer remains
  the authority.
- They refuse a few forms Picsou tolerates: spaces around a `ticker` or an `isin`, a date not
  written `YYYY-MM-DD`, an amount of more than 28 digits. A connector has no reason to send one.
- `PendingStore.take` hands an attempt over: release what it holds (a browser, an HTTP client)
  yourself when it ends, as `/complete` does in the reference connector.
- A `history` point dated today is refused, and today is Picsou's (`APP_TIMEZONE`). The models do
  not know it and let a doubtful day through: leave today out yourself, and yesterday too when
  the connector's clock is ahead of Picsou's.
- A model reports a broken rule of several fields (a cost stated twice, an instrument named
  twice) on the object, where Picsou names one field.
- The contract test looks for the values of `login` and `code` in every answer and log line:
  choose values that appear nowhere in the fixtures (a code that is also an amount fails it).
- `create_connector_app` validates the manifest at import, its size included: a connector the
  models refuse does not start, instead of being listed `MANIFEST_INVALID`.
- An exception a route did not foresee is answered `INTERNAL_ERROR` by a middleware, so that
  the server never logs its message. Do not replace it with an exception handler.

## Tests

- `services/base/test_external.py`: what the models accept and refuse, mirroring the backend's
  tests; the codes; the session helpers; the app's answers to a malformed body and to an
  exception.
- `services/example-auth/test_contract.py`: the reference connector keeps
  `ExternalConnectorContract`.
- `services/example-auth/test_main.py`: each call, the second factor and its tries, an expired
  session, a provider that changed, positions that do not add up.
- `.github/tests/test_sidecar_workflows.py`:
  `test_the_reference_connector_is_tested_and_never_published_nor_deployed`.

## Links

- [Connectors that live outside the repository](./external-connectors.md)
- [The snapshot contract](./snapshot-contract.md) and its ADR,
  [The snapshot contract, version 1](../decisions/2026-12-22-snapshot-contract-v1.md)
- Issue: #1264
