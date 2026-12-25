# Feature: Restore Soft-Deleted Accounts

> Last updated: 2026-12-19

## Context

Deleting an account sets `account.deleted_at` (soft delete, V30). Balance history, transactions and holdings stay in the database, and every sync refuses to bring the account back ("skipping resurrection"): a provider sending the same id again is not consent to undo a delete. Before this feature only two reconnect flows undid a delete (Trade Republic for the whole provider, Revolut for a selected account). Every other connector and every manual account needed a database edit.

## How it works

### Endpoints

- `GET /api/accounts/deleted` returns the member's own soft-deleted accounts (`DeletedAccountResponse[]`: `id`, `name`, `type`, `provider`, `institutionName`, `currency`, `currentBalance`, `isManual`, `deletedAt`), most recently deleted first. `deletedAt` is the stored wall-clock time read back in `app.timezone` and sent as UTC.
- `POST /api/accounts/{id}/restore` clears `deleted_at` and returns the restored `AccountResponse`.
  - `404` for an unknown id, a live account, or an account the member does not own. A co-owner neither sees nor restores it: deleting and restoring are owner actions, like the delete itself (`find_owned`).
  - `409` with code `ACCOUNT_RESTORE_DUPLICATE` when another live account of the member has the same external identity or the same `(iban, currency)`. Restoration leaves both histories intact. Check which account owns each history before resolving the conflict.
  - For [CIC and Crédit Mutuel](./cic-banking.md#crédit-mutuel), restoration and sync lock the same accounts. Both the old and new external keys identify a duplicate when the bank and number match. The same number at two known, different banks is allowed. A legacy key with an unknown bank conflicts with either bank on that number. The IBAN and currency check still applies.
  - `409` with code `ACCOUNT_RESTORE_WALLET_REMOVED` for a crypto wallet account (`wallet_<chain>_<id>`) whose `wallet_address` row is gone. Its external id embeds that row id, and adding the address again gives a new id: the restored account would never sync and would count the same coins beside the new account.

### What comes back and what does not

- **Comes back as it was:** balance snapshots, transactions, holdings and `account_ownership` rows. The soft delete never touches them.
- **Syncs again:** connectors match the account by `external_account_id` once `deleted_at` is `NULL`, so the next sync updates it.
- **Stays removed:** `delete_account_with_impact` removes the connection (Enable Banking requisition, sidecar session, Wise token, ...) when the deleted account was its last live account. The restored account does not sync until the member reconnects in Sync. The settings card says so; it does not detect per account whether the connection is gone.
- **Stays cleared:** `debt.linked_account_id` and `peer_loan_terms.linked_account_id`, and the SCPI fund codes that `detach_scpi_funds` detached and tombstoned. Restoring a CORUM, Sofidy or Louve account therefore cannot clash with the fund-code unique indexes. The sync leaves the restored position alone until the member links its fund again, which clears the tombstone.

### UI

Settings → Space and system (`SystemSection.tsx`) shows a **Deleted accounts** card (`DeletedAccountsSection.tsx`, an Astryx list): each account with its institution or provider (or "Manual account"), its deletion date and a **Restore** button, one restore at a time. A 409 shows the duplicate or removed-wallet message in a dismissable error banner. Demo mode handles both endpoints (`frontend/src/demo/index.ts`).

### Key files

- `backend-rs/src/ledger/accounts.rs`: `find_soft_deleted_by_member`, `find_soft_deleted_by_id_and_member`, `restore_would_duplicate_external_id`, `restore_soft_deleted_by_id`
- `backend-rs/src/accounts/connection.rs`: `list_deleted_accounts`, `restore_account`
- `frontend/src/pages/settings/sections/DeletedAccountsSection.tsx`
- `frontend/src/features/accounts/{api,hooks}.ts`: `listDeleted`, `restore`, `useDeletedAccounts`, `useRestoreAccount`

## Tests

- `backend-rs/tests/integration/connectors/cic.rs` checks restoration across both key formats and banks.
- `backend-rs/tests/integration/accounts/restore.rs`: restore keeps history, transactions, holdings and co-ownership; a co-owner and another member get an empty list and 404; 404 for unknown and live ids; 409 on a live duplicate by external id and by IBAN + currency, none for the same IBAN in another currency; the sync guard lets the restored account match again; 409 for a wallet account whose wallet was removed.
- `frontend/src/pages/settings/sections/DeletedAccountsSection.test.tsx`

## Links

- Issue: #751
- Related: [account-visibility.md](./account-visibility.md), [2026-08-11-account-deletion-removes-its-connection.md](../decisions/2026-08-11-account-deletion-removes-its-connection.md)
