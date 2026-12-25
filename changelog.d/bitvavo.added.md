- **Track Bitvavo balances with a read-only API key.** Picsou includes funds reserved for open
  orders and shows fixed staking separately. It checks Bitvavo for missing EUR prices and keeps
  quantities visible even without a price. If a price disappears, Picsou can reuse the last
  Bitvavo price for up to seven days. Failed imports leave your previous balances and history intact.
  Existing snapshot senders using the reserved name `Bitvavo` must change only their `provider`
  label and keep their source and account identifiers to continue the same history.
