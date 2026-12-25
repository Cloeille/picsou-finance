-- A member asks to review new accounts separately at each bank.
-- Choices survive disconnects. No unapproved bank data goes into these tables.
CREATE TABLE IF NOT EXISTS cic_account_selection (
    member_id BIGINT NOT NULL REFERENCES family_member(id) ON DELETE CASCADE,
    site VARCHAR(20) NOT NULL CHECK (site IN ('CIC', 'CREDIT_MUTUEL')),
    revision VARCHAR(36) NOT NULL,
    PRIMARY KEY (member_id, site)
);

-- Remember whether resuming an existing account should make it visible again.
CREATE TABLE IF NOT EXISTS cic_account_pause (
    member_id BIGINT NOT NULL,
    site VARCHAR(20) NOT NULL,
    account_id BIGINT NOT NULL REFERENCES account(id) ON DELETE CASCADE,
    restore_visibility BOOLEAN NOT NULL,
    PRIMARY KEY (member_id, site, account_id),
    FOREIGN KEY (member_id, site) REFERENCES cic_account_selection(member_id, site) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_cic_account_pause_account ON cic_account_pause(account_id);
