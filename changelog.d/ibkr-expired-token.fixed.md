- **A refused Interactive Brokers token asks for a new one.** When IBKR refuses the Flex
  token (error 1012, expired, or 1015, invalid), the sync no longer fails "with no known
  cause": the connection is marked to reconnect, and the IBKR tab asks to check the token or
  paste a new one.
