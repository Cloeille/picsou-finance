- **A Fortuneo securities account's history goes back to its first operation.** The sync asked
  for one year of prices only, so a PEA's reconstructed history stopped a year before its first
  sync even though its operations went back further. Each instrument's prices are now asked from
  its first operation, as the IBKR sync does; the days already stored are kept as they are. Yahoo
  histories longer than five years are no longer cut at five years, for IBKR too.
