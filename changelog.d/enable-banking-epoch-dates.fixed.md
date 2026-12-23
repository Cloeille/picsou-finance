- **Enable Banking transactions are no longer dated 1970-01-01 (#1233).** Some banks (Crédit Agricole)
  send that day for a booking date they leave out: Picsou now reads the value date or the
  transaction date instead. Transactions already stored on that day move to their real one at the next
  sync, when they are less than 90 days old and the bank still lists them.
