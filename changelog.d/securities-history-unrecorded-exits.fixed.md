- **Securities history no longer counts shares that left without a trade.** A reverse split or a
  conversion reaches the ledger as movements that are neither a purchase nor a sale, so the
  rebuilt PEA/CTO history kept valuing the old shares at the new line's price: after a large
  reverse split, a few hundred euros of shares were drawn as millions for every day since. The
  replay is now anchored to the holdings the account reports today, and shares it counts beyond
  them are left out of every past day.
