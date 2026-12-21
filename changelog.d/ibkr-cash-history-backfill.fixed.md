- **An Interactive Brokers history imported before the day-by-day cash was stored gets it.** Once
  the Flex Query breaks the Cash Report out by day, a later sync (as soon as a new day of cash is
  stored) asks the history once more from the account's opening and draws the past days again
  with their cash, so a sale no longer shows as a drop until the money is invested again. Days a
  sync or a person wrote are kept.
