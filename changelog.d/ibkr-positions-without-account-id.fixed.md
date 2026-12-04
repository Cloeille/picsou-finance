- **Interactive Brokers positions without Account ID.** A Flex Query whose Open Positions section
  did not export Account ID emptied the real account and filed every position under an "IBKR"
  account with no number. The positions now sync to the account of the statement they sit in, and
  that numberless account is emptied (worth zero, history kept) so it no longer counts twice; it
  can then be deleted.
