# Feature: Encryption at Rest

> Last updated: 2026-11-05

## Context

Picsou stores sensitive credentials in PostgreSQL: crypto exchange API keys/secrets, the Trade Republic session state, and bank sync session IDs. A database compromise (backup leak, SQL injection, host access) would expose these credentials, granting attackers access to financial accounts. All sensitive fields are encrypted at the application layer using AES-256-GCM before storage.

## How it works

### CryptoEncryption component

`CryptoEncryption` is a Spring `@Component` that provides `encrypt(plainText)` and `decrypt(cipherText)` methods. It is injected into any service that handles sensitive credentials.

- **Algorithm**: `AES/GCM/NoPadding` -- authenticated encryption (confidentiality + integrity)
- **IV**: 12-byte random IV generated per encryption call
- **Tag**: 128-bit GCM authentication tag (tamper detection)
- **Storage format**: `Base64(IV || ciphertext || tag)` -- single string, stored in a `TEXT` column when a third party controls the plaintext length and in a sized `VARCHAR` when a known format bounds it (see *Column widths* below)
- **Key**: 256-bit symmetric key from `CRYPTO_ENCRYPTION_KEY` env var (Base64-encoded)
- **Startup behavior**: The application **refuses to start** if the key is not set. No plaintext fallback.

### What is encrypted

| Data | Entity | Column | Encrypted since |
|------|--------|--------|-----------------|
| Crypto exchange API key | `CryptoExchangeSession` | `api_key` | V15 (2026-04-08) |
| Crypto exchange API secret | `CryptoExchangeSession` | `api_secret` | V9 (initial) |
| Crypto exchange API passphrase | `CryptoExchangeSession` | `api_passphrase` | V155 (2026-11-21) |
| Trade Republic session state (refresh and device cookies) | `SidecarSession` (bank `TRADE_REPUBLIC`) | `session_state` | V149 (2026-11); was `trade_republic_session.session_token` / `refresh_token` from V15 |
| DEGIRO session blob | `DegiroSession` | `session_blob` | V71 (2026-08-10), `TEXT` since V86 |
| SimpleFIN access URL | `SimplefinConnection` | `access_url` | V113 (2026-10-06) |
| BoursoBank login and password (JSON), stored at every login | `SidecarSession` | `sidecar_session.encrypted_credentials` (`bank = 'BOURSO'`) | V103, moved by V142 |
| Crédit Mutuel Épargne Salariale login and password (JSON), stored at every login | `SidecarSession` | `sidecar_session.encrypted_credentials` (`bank = 'CMES'`) | V117, moved by V142 |
| CIC login and password (JSON), stored at every login | `SidecarSession` | `sidecar_session.encrypted_credentials` (`bank = 'CIC'`) | V121, moved by V142 |
| CORUM login and password (JSON), opt-in ("Remember my credentials"), NULL otherwise | `SidecarSession` | `sidecar_session.encrypted_credentials` (`bank = 'CORUM'`) | V127, moved by V142 |
| Caisse d'Epargne identifier of the last successful login (JSON, no password), NULL until then | `SidecarSession` | `sidecar_session.encrypted_credentials` (`bank = 'CAISSE_EPARGNE'`) | V145 (2026-11-09) |
| Banque Populaire identifier of the last successful login (JSON, no password), NULL until then | `SidecarSession` | `sidecar_session.encrypted_credentials` (`bank = 'BANQUE_POPULAIRE'`) | V148 (2026-11-09) |
| Caisse d'Epargne and Banque Populaire session cookies (no password is stored for either) | `SidecarSession` | `sidecar_session.session_state` (`bank IN ('CAISSE_EPARGNE', 'BANQUE_POPULAIRE')`) | V109 / V134, moved by V142 / V147 |
| Session of an [external connector](./external-connectors.md) (opaque; no login is stored); its URL and its name, `connector_url` and `connector_name`, are in clear | `SidecarSession` | `sidecar_session.session_state` (`bank = 'EXTERNAL'`) | V185 (2026-12-25) |
| Wise personal API token | `WiseConnection` | `api_token` | V131 (2026-11-03) |
| Natixis Interépargne session state (refresh token, device and employee ids; no password is stored) | `SidecarSession` | `sidecar_session.session_state` (`bank = 'NATIXIS'`) | V146 (2026-11-06) |
| BNP Paribas / Hello bank! session cookie jar (no customer number, keypad click, password or code is stored) | `SidecarSession` | `sidecar_session.session_state` (`bank = 'BNP'`) | V150 (2026-11-09) |

### What is NOT encrypted (and why)

- **Bank sync session IDs** (`requisition.requisition_id`): These are opaque references to Enable Banking sessions, not credentials. They cannot be reused to initiate new bank connections.
- **Wallet addresses**: Public blockchain data by nature.
- **Instrument logos** (`instrument_logo`): public company and fund marks, keyed by ticker. Like `security_profile`, the table reveals which tickers the household holds, not a credential, so it gets the same treatment as `price_snapshot` (see [holding-logos.md](./holding-logos.md)).
- **User password**: BCrypt-hashed (not encrypted) -- correct approach for passwords.
- **Finary credentials**: Stored in environment variables, not in the database. Out of scope for DB-level encryption.

### Key files

- `backend-rs/src/crypto/encryption.rs` -- AES-256-GCM encrypt/decrypt, key validation at startup
- `CryptoExchangeSyncService.java` encrypts the exchange API key, secret and passphrase on write and decrypts them on read.
- `backend-rs/src/connectors/trade_republic/sync.rs` -- Encrypts session/refresh tokens on store, decrypts on read
- `backend-rs/migrations/V15__widen_encrypted_columns.sql` -- Widens columns for encrypted values, truncates legacy plaintext

### Flow

```
Store credential:
  plainText --> CryptoEncryption.encrypt()
                  |
                  v
                generate random 12-byte IV
                  |
                  v
                AES-GCM encrypt with IV + key --> ciphertext + tag
                  |
                  v
                Base64(IV || ciphertext || tag) --> TEXT or VARCHAR column

Read credential:
  TEXT or VARCHAR column --> CryptoEncryption.decrypt()
                       |
                       v
                     Base64 decode --> IV || ciphertext || tag
                       |
                       v
                     AES-GCM decrypt with IV + key --> plainText
```

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Application-level encryption | Granular, works with any PostgreSQL, protects against DB dumps | pgcrypto (key in SQL), LUKS (only protects against disk theft) |
| AES-256-GCM | Authenticated encryption, standard, no padding oracle | AES-CBC (no integrity check), ChaCha20 (less Java support) |
| Mandatory key at startup | Prevents silent plaintext storage in misconfigured deployments | Optional key with warning (easy to miss, critical for finance app) |
| Truncate legacy data in V15 | Clean break; old plaintext values cannot be decrypted by new code | Graceful migration (complex, needs key in SQL migration) |
| Single shared key | Simple; sufficient for single-user self-hosted app | Per-field or per-entity keys (unnecessary complexity) |

## Gotchas / Pitfalls

- **Key is mandatory**: The app will not start without `CRYPTO_ENCRYPTION_KEY`. Generate with: `openssl rand -base64 32`.
- **Lost key = re-enter credentials**: If the encryption key is lost, encrypted data cannot be recovered. The user must re-add crypto exchanges and re-authenticate Trade Republic.
- **V15 truncates existing sessions**: After deploying V15, all crypto exchange sessions and TR sessions are cleared. Users must re-enter API keys and re-authenticate TR. This is a one-time migration cost.
- **Column widths.** An encrypted value takes `4 * ceil((n + 28) / 3)` characters for `n` plaintext bytes. This includes the 12-byte IV and 16-byte tag. `VARCHAR(2000)` can hold up to 1472 plaintext bytes, and `VARCHAR(4000)` up to 2972. Third-party tokens can outgrow these limits after a successful login (#115), so `degiro_session.session_blob` (since V86) and `sidecar_session.session_state` use `TEXT`. The exchange columns `api_key`, `api_secret` and `api_passphrase` use `VARCHAR(500)`. The passphrase is limited to 200 characters and 347 UTF-8 bytes before authentication.
- **No key rotation**: A single key is used for all encryption. If compromised, all secrets must be re-encrypted. No versioning mechanism exists yet.
- **Decryption failure on corrupt data**: If a stored value is not valid AES-GCM ciphertext (e.g., legacy plaintext), `decrypt()` throws `RuntimeException`. Callers should handle this gracefully (crypto sync sets status to ERROR; TR treats it as expired session; CORUM clears stored credentials that no longer decrypt or parse and ends the run as `SESSION_EXPIRED`).

## Tests

- `CryptoEncryptionCiphertextGrowthTest` verifies ciphertext size at the `VARCHAR(500)` boundary. `CryptoExchangeSyncServiceTest` verifies passphrase encryption on add and decryption during sync.

## Links

- Related ADR: [AES-256-GCM for crypto secrets](../decisions/2026-03-01-aes-gcm-crypto-secrets.md)
- Related feature: [Crypto tracking](./crypto-tracking.md)
- Related feature: [Trade Republic](./trade-republic.md)
