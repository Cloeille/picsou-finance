- **An account in another currency no longer gets a false point on its curve** when the exchange
  rate is unavailable during a sync or the daily snapshot: 5,000 PLN was recorded as 5,000 EUR, and
  its past was then never drawn. The balance is saved, and the point waits for the rate.
