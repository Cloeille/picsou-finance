- **Kraken exchange sync (#886).** Kraken, listed in Sync > Crypto exchanges but refused until now,
  connects with a read-only API key (the "Query Funds" permission) and secret. Spot balances and
  Kraken Earn balances (`DOT.S`, `XBT.M`...) sync as spot and staking positions, with Kraken's
  legacy asset codes (`XXBT`, `XETH`, `ZEUR`...) read as BTC, ETH, EUR.
