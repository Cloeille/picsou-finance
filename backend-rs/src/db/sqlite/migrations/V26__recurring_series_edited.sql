-- PostgreSQL V179__recurring_series_edited: the figures of a series the member changed by hand stay
-- until a new payment comes (`edited`), and an amount they typed is no price the payee asked
-- (`amount_typed`).
ALTER TABLE recurring_series ADD COLUMN edited INTEGER NOT NULL DEFAULT 0 CHECK (edited IN (0, 1));
ALTER TABLE recurring_series ADD COLUMN amount_typed INTEGER NOT NULL DEFAULT 0 CHECK (amount_typed IN (0, 1));
