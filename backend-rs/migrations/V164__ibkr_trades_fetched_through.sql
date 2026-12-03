-- The last day the IBKR trade history was fetched through: the next sync asks again from a week
-- before it, instead of from the newest trade, which can be years old on a buy-and-hold account.
-- NULL until a first complete fetch, which then starts at the account's opening.
ALTER TABLE ibkr_connection ADD COLUMN trades_fetched_through DATE;
