- **Securities history no longer steps up on the day of the sync.** The rebuilt PEA/CTO history only
  counted the lines it had market prices for, so unlisted shares, a loyalty-bonus line under its own
  ISIN and the cash pocket were missing from every past day and appeared at once in today's value.
  They now join the history at today's value: a line from the first operation that names it, the
  cash on every day.
