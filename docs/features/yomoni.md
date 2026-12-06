# Yomoni assurance-vie

Open **Sync → Investing → Yomoni** and sign in with the email address and
password used for the Yomoni customer space. The first sync imports each
supported contract as an assurance-vie account. Subsequent syncs update its
balance, net invested amount and fund holdings. Account names are preserved.

The connector supports Suravenir assurance-vie contracts with one active
discretionary compartment. It checks every contract before replacing any
holdings. An unsupported envelope, an unfamiliar sign-in challenge or an
incomplete portfolio stops the import. Transactions and historical provider
balances are outside this first version.

Picsou stores the encrypted Cognito refresh token for the member. Sync All
and scheduled member syncs can reuse it. When Yomoni refuses the token,
sign in again on the Yomoni tab. Disconnecting forgets the local token and
keeps imported accounts. Deleting the last linked account also removes the
connection.

The [implementation proposal](../decisions/2026-12-03-yomoni-sync.md) links
the account-holder investigation and describes the live acceptance check.
