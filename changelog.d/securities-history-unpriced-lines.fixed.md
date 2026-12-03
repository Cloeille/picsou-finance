- **Securities history no longer steps up on the day of the sync because of unlisted lines.** The
  rebuilt PEA/CTO history only counted the lines it had market prices for, so lines that have no
  price anywhere (unlisted shares, a loyalty-bonus line under its own ISIN) were missing from every
  past day and appeared at once in today's value. They now join the history at today's value, in
  proportion to the shares held each day. Days already drawn by an earlier version keep their
  figures; the cash pocket is still left out of past days.
