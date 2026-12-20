-- A member asks to review new accounts separately at each bank.
-- Choices survive disconnects. No unapproved bank data goes into these tables.
CREATE TABLE IF NOT EXISTS cic_account_selection (
    member_id INTEGER NOT NULL REFERENCES family_member(id) ON DELETE CASCADE,
    site TEXT NOT NULL CHECK (site IN ('CIC', 'CREDIT_MUTUEL')),
    revision TEXT NOT NULL,
    PRIMARY KEY (member_id, site)
);

-- Remember whether resuming an existing account should make it visible again.
CREATE TABLE IF NOT EXISTS cic_account_pause (
    member_id INTEGER NOT NULL,
    site TEXT NOT NULL,
    account_id INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE,
    restore_visibility INTEGER NOT NULL CHECK (restore_visibility IN (0, 1)),
    PRIMARY KEY (member_id, site, account_id),
    FOREIGN KEY (member_id, site) REFERENCES cic_account_selection(member_id, site) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_cic_account_pause_account ON cic_account_pause(account_id);
