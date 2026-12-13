- **Price aliases: a line without a price of its own can follow another instrument (#1034).**
  `PUT /api/accounts/{id}/holdings/{ticker}/price-alias` records that a line (loyalty-bonus shares
  quoted under their own ISIN, an unquoted fund class) follows a listed instrument one to one. The
  instrument's price history is fetched, by ISIN when the target is an ISIN, and the PEA or
  securities account's history is rebuilt with it on the days it can draw, so the line no longer
  appears out of nowhere on the day of the sync. The screen to set it comes in a separate change.
