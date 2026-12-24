-- The figures of a series the member changed by hand stay until a new payment comes (`edited`), and an
-- amount they typed is no price the payee asked (`amount_typed`). SQLite counterpart:
-- backend-rs/src/db/sqlite/migrations/V26__recurring_series_edited.sql.
ALTER TABLE recurring_series ADD COLUMN edited BOOLEAN NOT NULL DEFAULT FALSE;
ALTER TABLE recurring_series ADD COLUMN amount_typed BOOLEAN NOT NULL DEFAULT FALSE;
